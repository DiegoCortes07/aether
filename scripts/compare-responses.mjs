#!/usr/bin/env node
import { readFileSync } from 'node:fs';

function compare(a, b, largerWins) {
  if (a === b) return 'Tie';
  return (largerWins ? a > b : a < b) ? 'With Aether' : 'Without Aether';
}
function words(text) {
  return text.trim().split(/\s+/u).filter(Boolean).length;
}
function clean(text) {
  return text.replace(/[\r\n]+/g, ' ').replace(/([\\`*_{}\[\]<>|#])/g, '\\$1');
}
function report(data) {
  if (!Array.isArray(data?.questions) || data.questions.length === 0) throw new Error('questions must be a non-empty array');
  const counts = { detail: [0, 0, 0], speed: [0, 0, 0] };
  const labels = ['With Aether', 'Without Aether', 'Tie'];
  const sections = data.questions.map((item, i) => {
    if (typeof item?.question !== 'string' || !item.question.trim()) throw new Error(`question ${i + 1} must have text`);
    for (const key of ['withAether', 'withoutAether']) {
      const entry = item[key];
      if (typeof entry?.response !== 'string' || !entry.response.trim() || !Number.isFinite(entry.durationMs) || entry.durationMs < 0) {
        throw new Error(`question ${i + 1}: ${key} requires non-empty response and non-negative durationMs`);
      }
    }
    const a = item.withAether, b = item.withoutAether;
    const aw = words(a.response), bw = words(b.response);
    const detail = compare(aw, bw, true), speed = compare(a.durationMs, b.durationMs, false);
    counts.detail[labels.indexOf(detail)]++;
    counts.speed[labels.indexOf(speed)]++;
    return `## ${i + 1}. ${clean(item.question)}\n\n- With Aether: ${aw} words, ${a.durationMs} ms\n- Without Aether: ${bw} words, ${b.durationMs} ms\n- More detail (word count): ${detail}\n- Faster: ${speed}`;
  });
  const totals = (v) => `With Aether ${v[0]}, Without Aether ${v[1]}, ties ${v[2]}`;
  return `# Response comparison\n\nDetail is approximated by whitespace-separated word count; it does not measure accuracy or quality. Times are the supplied elapsed milliseconds.\n\n${sections.join('\n\n')}\n\n## Summary\n\n${data.questions.length} questions\n\n- More words: ${totals(counts.detail)}\n- Faster: ${totals(counts.speed)}\n`;
}
try {
  if (process.argv.length !== 3) throw new Error('Usage: node scripts/compare-responses.mjs <input.json>');
  process.stdout.write(report(JSON.parse(readFileSync(process.argv[2], 'utf8').replace(/^\uFEFF/, ''))));
} catch (error) {
  console.error(`Error: ${error.message}`);
  process.exitCode = 1;
}
