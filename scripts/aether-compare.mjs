#!/usr/bin/env node
// Compares answers already captured from two sessions that asked the same questions with the same model: one with
// Aether (`condition: "aether"`) and one without (`condition: "baseline"`). It reads records, pairs them by question
// and model, and reports time, detail and (when the records say what a good answer covers) coverage per answer, plus
// a summary. It launches no agent and calls no provider: everything comes from the input files.
//
//   node scripts/aether-compare.mjs answers.jsonl [more.json ...] [--json]
//
// Input: JSON Lines (one record per line) or a JSON array of records. See docs/aether-compare.md for the format.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

export const CONDITIONS = ['aether', 'baseline'];

// Question text compared ignoring case and runs of whitespace, so a re-typed question still pairs.
export function questionKey(question) {
  return question.trim().replace(/\s+/g, ' ').toLowerCase();
}

// Milliseconds the answer took, from `durationMs` when the capture recorded it, else from `startedAt`/`endedAt`
// (anything `Date.parse` reads). Null when neither gives a non-negative number: the time was not measured.
export function durationOf(record) {
  if (record.durationMs !== undefined && record.durationMs !== null) {
    const ms = Number(record.durationMs);
    return Number.isFinite(ms) && ms >= 0 ? ms : null;
  }
  if (record.startedAt && record.endedAt) {
    const ms = Date.parse(record.endedAt) - Date.parse(record.startedAt);
    return Number.isFinite(ms) && ms >= 0 ? ms : null;
  }
  return null;
}

const PATH_RE = /(?:[\w.-]+[\\/])+[\w.-]+\.[A-Za-z0-9]+|\b[\w-]+\.(?:rs|ts|tsx|js|mjs|cjs|py|go|md|json|toml|ya?ml|css|html)\b/g;

// Structural detail of an answer: how much it says and how many concrete references it gives.
export function detailOf(answer) {
  const text = answer.replace(/\r\n/g, '\n');
  const fences = text.match(/^```/gm) || [];
  const prose = text.replace(/```[\s\S]*?```/g, ' ');
  return {
    chars: text.length,
    words: (text.match(/\S+/g) || []).length,
    lines: text.split('\n').filter((line) => line.trim()).length,
    listItems: (text.match(/^\s*(?:[-*+]|\d+[.)])\s+\S/gm) || []).length,
    headings: (text.match(/^#{1,6}\s+\S/gm) || []).length,
    codeBlocks: Math.floor(fences.length / 2),
    inlineCode: (prose.match(/`[^`\n]+`/g) || []).length,
    fileRefs: new Set(text.match(PATH_RE) || []).size,
  };
}

// Share of the expected points (case-insensitive substrings) the answer mentions, with the ones it missed.
// Null when the question has no expected points: quality is then not evaluated.
export function coverageOf(answer, expected) {
  if (!expected.length) return null;
  const lower = answer.toLowerCase();
  const missing = expected.filter((point) => !lower.includes(point.toLowerCase()));
  return { ratio: (expected.length - missing.length) / expected.length, hit: expected.length - missing.length, of: expected.length, missing };
}

// Checks one raw record and returns it normalised, or the reason it cannot be used.
export function validate(raw) {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return { error: 'not an object' };
  for (const field of ['question', 'model', 'condition', 'answer']) {
    if (typeof raw[field] !== 'string' || !raw[field].trim()) return { error: `missing ${field}` };
  }
  if (!CONDITIONS.includes(raw.condition)) return { error: `condition must be "aether" or "baseline", not "${raw.condition}"` };
  if (raw.expected !== undefined && !(Array.isArray(raw.expected) && raw.expected.every((p) => typeof p === 'string'))) {
    return { error: 'expected must be a list of strings' };
  }
  if (raw.score !== undefined && !(typeof raw.score === 'number' && Number.isFinite(raw.score))) {
    return { error: 'score must be a number' };
  }
  return {
    record: {
      question: raw.question.trim(),
      model: raw.model.trim(),
      condition: raw.condition,
      answer: raw.answer,
      durationMs: durationOf(raw),
      source: typeof raw.source === 'string' ? raw.source : null,
      expected: (raw.expected || []).map((p) => p.trim()).filter(Boolean),
      score: raw.score ?? null,
    },
  };
}

// Records of one file: a JSON array, or JSON Lines. Each record remembers where it came from for the issues list.
export function parseInput(text, origin) {
  const trimmed = text.trim();
  if (!trimmed) return { records: [], issues: [] };
  if (trimmed.startsWith('[')) {
    try {
      const list = JSON.parse(trimmed);
      return { records: list.map((value, i) => ({ value, at: `${origin}[${i}]` })), issues: [] };
    } catch (err) {
      return { records: [], issues: [{ at: origin, problem: `invalid JSON: ${err.message}` }] };
    }
  }
  const records = [];
  const issues = [];
  text.split(/\r?\n/).forEach((line, i) => {
    if (!line.trim()) return;
    try {
      records.push({ value: JSON.parse(line), at: `${origin}:${i + 1}` });
    } catch (err) {
      issues.push({ at: `${origin}:${i + 1}`, problem: `invalid JSON: ${err.message}` });
    }
  });
  return { records, issues };
}

function measure(record, expected) {
  return {
    source: record.source,
    durationMs: record.durationMs,
    detail: detailOf(record.answer),
    coverage: coverageOf(record.answer, expected),
    score: record.score,
  };
}

function difference(a, b) {
  return a === null || a === undefined || b === null || b === undefined ? null : a - b;
}

// Pairs records by question and model and measures each pair. A key with a condition missing, or with the same
// condition twice, is not compared: it is listed in `issues` so nothing is silently dropped or double-counted.
export function compare(entries) {
  const issues = [];
  const groups = new Map();
  for (const { value, at } of entries) {
    const checked = validate(value);
    if (checked.error) {
      issues.push({ at, problem: checked.error });
      continue;
    }
    const { record } = checked;
    const key = `${record.model}\u0000${questionKey(record.question)}`;
    if (!groups.has(key)) groups.set(key, { question: record.question, model: record.model, aether: [], baseline: [] });
    groups.get(key)[record.condition].push({ record, at });
  }

  const pairs = [];
  for (const group of groups.values()) {
    const label = `"${group.question}" (${group.model})`;
    const duplicated = CONDITIONS.filter((c) => group[c].length > 1);
    const absent = CONDITIONS.filter((c) => group[c].length === 0);
    if (duplicated.length) {
      for (const c of duplicated) {
        issues.push({ at: group[c].map((e) => e.at).join(', '), problem: `${label}: ${group[c].length} ${c} answers, expected one` });
      }
      continue;
    }
    if (absent.length) {
      issues.push({ at: group[CONDITIONS.find((c) => group[c].length)][0].at, problem: `${label}: no ${absent[0]} answer` });
      continue;
    }
    const aether = group.aether[0].record;
    const baseline = group.baseline[0].record;
    const expected = [...new Set([...aether.expected, ...baseline.expected])];
    const a = measure(aether, expected);
    const b = measure(baseline, expected);
    pairs.push({
      question: group.question,
      model: group.model,
      expected,
      aether: a,
      baseline: b,
      delta: {
        durationMs: difference(a.durationMs, b.durationMs),
        words: a.detail.words - b.detail.words,
        fileRefs: a.detail.fileRefs - b.detail.fileRefs,
        coverage: a.coverage && b.coverage ? a.coverage.ratio - b.coverage.ratio : null,
        score: difference(a.score, b.score),
      },
    });
  }
  return { pairs, issues, summary: summarize(pairs) };
}

function mean(values) {
  return values.length ? values.reduce((s, v) => s + v, 0) / values.length : null;
}

function median(values) {
  if (!values.length) return null;
  const sorted = [...values].sort((x, y) => x - y);
  const mid = Math.floor(sorted.length / 2);
  return sorted.length % 2 ? sorted[mid] : (sorted[mid - 1] + sorted[mid]) / 2;
}

// Per metric: the pairs where both sides have a value, each side's mean (and median for time), and how many pairs
// each side wins. For time lower wins; for detail, coverage and score higher wins. Ties count apart.
function side(pairs, pick, lowerWins) {
  const both = pairs.filter((p) => pick(p.aether) !== null && pick(p.baseline) !== null);
  const a = both.map((p) => pick(p.aether));
  const b = both.map((p) => pick(p.baseline));
  const wins = { aether: 0, baseline: 0, tie: 0 };
  both.forEach((_, i) => {
    if (a[i] === b[i]) wins.tie++;
    else if ((a[i] < b[i]) === lowerWins) wins.aether++;
    else wins.baseline++;
  });
  return {
    pairs: both.length,
    aether: { mean: mean(a), median: median(a) },
    baseline: { mean: mean(b), median: median(b) },
    wins,
  };
}

export function summarize(pairs) {
  return {
    pairs: pairs.length,
    durationMs: side(pairs, (m) => m.durationMs, true),
    words: side(pairs, (m) => m.detail.words, false),
    fileRefs: side(pairs, (m) => m.detail.fileRefs, false),
    coverage: side(pairs, (m) => (m.coverage ? m.coverage.ratio : null), false),
    score: side(pairs, (m) => m.score, false),
  };
}

function seconds(ms) {
  return ms === null ? 'not measured' : `${(ms / 1000).toFixed(1)} s`;
}

function percent(coverage) {
  return coverage ? `${Math.round(coverage.ratio * 100)}% (${coverage.hit}/${coverage.of})` : 'not evaluated';
}

function signed(value, unit = '') {
  if (value === null) return 'n/a';
  return `${value > 0 ? '+' : ''}${Number.isInteger(value) ? value : value.toFixed(2)}${unit}`;
}

function summaryLine(name, s, format) {
  if (!s.pairs) return `${name}: no pair has both values`;
  const value = (v) => (v === null ? 'n/a' : format(v));
  return `${name} (${s.pairs} pairs): aether mean ${value(s.aether.mean)}, median ${value(s.aether.median)} · ` +
    `baseline mean ${value(s.baseline.mean)}, median ${value(s.baseline.median)} · ` +
    `wins aether ${s.wins.aether}, baseline ${s.wins.baseline}, tie ${s.wins.tie}`;
}

// Plain-text report: one block per pair, then the summary, then every record or key that was not compared.
export function report({ pairs, issues, summary }) {
  const out = [];
  for (const p of pairs) {
    out.push(`## ${p.question}`, `model: ${p.model}`);
    for (const c of CONDITIONS) {
      const m = p[c];
      const d = m.detail;
      out.push(`  ${c.padEnd(8)} time ${seconds(m.durationMs)} · ${d.words} words, ${d.lines} lines, ${d.listItems} list items, ` +
        `${d.headings} headings, ${d.codeBlocks} code blocks, ${d.inlineCode} inline code, ${d.fileRefs} file refs · ` +
        `coverage ${percent(m.coverage)}${m.score === null ? '' : ` · score ${m.score}`}${m.source ? ` · source ${m.source}` : ''}`);
      if (m.coverage && m.coverage.missing.length) out.push(`           missing: ${m.coverage.missing.join('; ')}`);
    }
    const t = p.delta.durationMs;
    out.push(`  aether vs baseline: time ${t === null ? 'n/a' : signed(t / 1000, ' s')}, words ${signed(p.delta.words)}, ` +
      `file refs ${signed(p.delta.fileRefs)}, coverage ${p.delta.coverage === null ? 'n/a' : signed(Math.round(p.delta.coverage * 100), ' pts')}` +
      `${p.delta.score === null ? '' : `, score ${signed(p.delta.score)}`}`, '');
  }
  out.push('# Summary', `pairs compared: ${summary.pairs}`);
  out.push(summaryLine('time', summary.durationMs, (v) => seconds(v)));
  out.push(summaryLine('words', summary.words, (v) => v.toFixed(1)));
  out.push(summaryLine('file refs', summary.fileRefs, (v) => v.toFixed(1)));
  out.push(summaryLine('coverage', summary.coverage, (v) => `${Math.round(v * 100)}%`));
  out.push(summaryLine('score', summary.score, (v) => v.toFixed(2)));
  if (issues.length) {
    out.push('', `# Not compared (${issues.length})`);
    for (const issue of issues) out.push(`- ${issue.at}: ${issue.problem}`);
  }
  return out.join('\n') + '\n';
}

export function main(argv) {
  const json = argv.includes('--json');
  const files = argv.filter((a) => a !== '--json');
  if (!files.length) {
    return { code: 2, stderr: 'usage: node scripts/aether-compare.mjs <answers.jsonl|answers.json> [...] [--json]\n', stdout: '' };
  }
  const entries = [];
  const readIssues = [];
  for (const file of files) {
    let text;
    try {
      text = fs.readFileSync(file, 'utf8');
    } catch (err) {
      return { code: 2, stderr: `cannot read ${file}: ${err.code || err.message}\n`, stdout: '' };
    }
    const parsed = parseInput(text, path.basename(file));
    entries.push(...parsed.records);
    readIssues.push(...parsed.issues);
  }
  const result = compare(entries);
  result.issues.unshift(...readIssues);
  return { code: 0, stdout: json ? JSON.stringify(result, null, 2) + '\n' : report(result), stderr: '' };
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const { code, stdout, stderr } = main(process.argv.slice(2));
  process.stdout.write(stdout);
  process.stderr.write(stderr);
  process.exitCode = code;
}
