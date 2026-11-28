// Port of assistant::redact in src-tauri/src/assistant.rs. Keep both implementations in sync.
const REDACTED = '[redacted]';
const prefixes = [
  ['sk-', 16], ['sk_', 16], ['pk_live', 12], ['AIza', 20], ['ghp_', 16], ['gho_', 16], ['ghs_', 16],
  ['ghu_', 16], ['github_pat_', 16], ['xox', 12], ['AKIA', 16], ['ASIA', 16], ['glpat-', 16], ['eyJ', 20],
];
const keys = ['password', 'passwd', 'pwd', 'secret', 'token', 'apikey', 'api_key', 'authorization', 'credential', 'private_key'];
const schemes = ['bearer', 'basic', 'token', 'digest', 'negotiate'];
const identifierFields = new Set([
  'id', 'uuid', 'parentUuid', 'sessionId', 'session_id', 'parent_session_id', 'parent_thread_id',
  'call_id', 'toolCallId', 'tool_use_id', 'conversationId', 'messageId', 'parentId',
]);
const uuid = /^[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}$/i;
const callIdentifier = /^(?:call_|toolu_|toolu_bdrk_|fc_|msg_|rs_|item_)[a-z0-9]{8,128}$/i;
const ws = '\\p{White_Space}';
const tokenize = new RegExp(`[^${ws},;"'\u0060()<>{}\\[\\]]+`, 'gu');
const separatorFollows = new RegExp(`^[${ws}"']*[:=]`, 'u');
const sensitive = word => {
  const key = word.replace(/^[^\p{L}\p{N}]+|[^\p{L}\p{N}]+$/gu, '').toLowerCase().replace(/[-.]/g, '_');
  return keys.some(part => key.includes(part)) || key.endsWith('_key');
};
const secret = word => prefixes.some(([p, min]) => word.startsWith(p) && Buffer.byteLength(word) >= min)
  || (word.length >= 32 && /[0-9]/.test(word) && (
    (/^[a-z0-9_+=-]+$/i.test(word) && /[a-z]/i.test(word))
    || (/^[a-z0-9/+_=-]+$/i.test(word) && !word.startsWith('/') && /[A-Z]/.test(word) && /[a-z]/.test(word))
  ));

// Stages return edits, not regenerated strings: the caller projects them onto the original JSON escapes.
function pemEdits(text) {
  const edits = [];
  for (let from = 0, start; (start = text.indexOf('-----BEGIN', from)) !== -1;) {
    from = start + 10;
    if (!text.slice(start).split('\n', 1)[0].includes('PRIVATE KEY')) continue;
    const footer = text.indexOf('-----END', start);
    const end = footer < 0 ? -1 : text.indexOf('-----', footer + 8);
    from = end < 0 ? text.length : end + 5;
    edits.push([start, from, '[redacted private key]']);
  }
  return edits;
}

function urlEdits(text) {
  const edits = [];
  const authority = new RegExp(`://([^/?#"'\u0060)<>${ws}]*)`, 'gu');
  for (const match of text.matchAll(authority)) {
    const at = match[1].lastIndexOf('@');
    if (at >= 0) edits.push([match.index + 3, match.index + 3 + at, REDACTED]);
  }
  return edits;
}

function tokenEdits(text, state = { maskNext: false }) {
  const edits = [];
  for (const { 0: token, index } of text.matchAll(tokenize)) {
    const lower = token.toLowerCase();
    const end = index + token.length;
    if (/^[:=]+$/.test(token)) continue;
    if (state.maskNext) {
      if (schemes.includes(lower)) continue;
      edits.push([index, end, REDACTED]);
      state.maskNext = false;
      continue;
    }
    if (['bearer', 'basic', '-u', '--user'].includes(lower)) {
      state.maskNext = true;
      continue;
    }
    const sep = token.includes('=') ? token.indexOf('=') : token.search(/:(?!\/\/)/);
    if (sep > 0) {
      const value = token.slice(sep + 1);
      if (sensitive(token.slice(0, sep))) {
        if (value) edits.push([index + sep + 1, end, REDACTED]);
        else state.maskNext = true;
        continue;
      }
      if (secret(value)) {
        edits.push([index + sep + 1, end, REDACTED]);
        continue;
      }
    }
    if (sensitive(token) && (token.startsWith('-') || separatorFollows.test(text.slice(end)))) state.maskNext = true;
    else if (secret(token)) edits.push([index, end, REDACTED]);
  }
  return edits;
}

function apply(text, edits) {
  let from = 0;
  return edits.map(([start, end, value]) => {
    const prefix = text.slice(from, start);
    from = end;
    return prefix + value;
  }).join('') + text.slice(from);
}

export function redact(text) {
  for (const edits of [pemEdits, urlEdits, tokenEdits]) text = apply(text, edits(text));
  return text;
}

const escapeRe = s => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
function pathShape(value) {
  const slash = value.includes('\\') ? '\\' : '/';
  const normal = value.replaceAll('\\', '/').replace(/\/$/, '');
  const win = /^(?:([a-z]):\/|\/([a-z])\/)(.+)/i.exec(normal);
  if (win) return { drive: (win[1] || win[2]).toUpperCase(), tail: win[3], slash };
  if (/^\/(?!\/).+/.test(normal) && slash === '/') return { tail: normal.slice(1), slash };
  return null;
}

export function pathRewriter(home, temp, projects) {
  const unique = new Set();
  const rules = [[temp, '<SCRATCH>'], ...projects.map(project => [project, '<PROJECT>']), [home, '<HOME>']]
    .flatMap(([value, tag]) => {
      const shape = pathShape(value);
      if (!shape) return [];
      const { drive, tail } = shape;
      const key = drive ? `${drive}:/${tail.toLowerCase()}` : `/${tail}`;
      if (unique.has(key)) return [];
      unique.add(key);
      return [{ drive, tail, tag, key }];
    });
  let project = 0;
  for (const rule of rules) {
    if (rule.tag === '<PROJECT>' && ++project > 1) rule.tag = `<PROJECT_${project}>`;
  }
  for (const rule of rules.sort((a, b) => b.key.length - a.key.length)) {
    const { drive, tail } = rule;
    const segment = tail.split('/').map(escapeRe).join(drive ? '[/\\\\]' : '/');
    const prefix = drive ? `(${drive}:[/\\\\]|/${drive}/)` : '(/)';
    // Preserve file:/// URIs as well as path suffixes, but do not match inside unrelated path components.
    rule.pattern = new RegExp(`(${drive ? 'file:///' : 'file://'}|^|[^\\p{L}\\p{N}_.:/\\\\-])${prefix}${segment}(?=$|[\\p{White_Space}/\\\\"'\u0060,;:!?<>()[\\]{}])`, drive ? 'giu' : 'gu');
  }
  return text => {
    const edits = [];
    for (const { tag, pattern } of rules) {
      for (const match of text.matchAll(pattern)) {
        const start = match.index + match[1].length + match[2].length;
        const end = match.index + match[0].length;
        if (!edits.some(([left, right]) => start < right && end > left)) edits.push([start, end, tag]);
      }
    }
    return edits.sort((a, b) => a[0] - b[0]);
  };
}

export function normalizePath(text, paths) {
  return apply(text, paths(text));
}

// Tokenize validated JSON, keeping the structural location of every string value. This also
// visits duplicate keys without re-serializing them or changing the original numeric literals.
function strings(json, visit) {
  const tokens = json.matchAll(/"(?:[^"\\]|\\[\s\S])*"|[{}[\]:,]|[^\s{}[\]:,"]+/g);
  let token = tokens.next().value;
  const advance = () => { token = tokens.next().value; };
  function value(location, depth) {
    if (depth > 128) throw new Error('JSON nesting limit');
    const [raw] = token;
    if (raw === '{' || raw === '[') {
      const object = raw === '{';
      advance();
      for (let i = 0; token[0] !== (object ? '}' : ']'); i++) {
        const key = object ? JSON.parse(token[0]) : i;
        if (object) { advance(); advance(); }
        value([...location, key], depth + 1);
        if (token[0] === ',') advance();
      }
    } else if (raw.startsWith('"')) {
      visit(raw, token.index, location);
    }
    advance();
  }
  value([], 0);
}

function pieces(raw) {
  return [...raw.slice(1, -1).matchAll(/\\u[0-9a-f]{4}|\\[\s\S]|[^\\]/gi)]
    .map(match => ({ raw: match[0], index: match.index }));
}
const jsonBody = text => JSON.stringify(text).slice(1, -1);
function replacePieces(tape, edits, encode = jsonBody) {
  let from = 0;
  const out = [];
  for (const [start, end, value] of edits) {
    while (from < start) out.push(tape[from++]);
    // One entry per decoded UTF-16 code unit is needed for the next redaction stage.
    for (const unit of value.split('')) out.push({ raw: encode(unit) });
    from = end;
  }
  return out.concat(tape.slice(from));
}

function originalEdits(tape, length, offset, edits) {
  let from = 0;
  let replacement = '';
  for (const piece of tape) {
    if (piece.index === undefined) {
      replacement += piece.raw;
      continue;
    }
    if (from < piece.index || replacement) edits.push([offset + from, offset + piece.index, replacement]);
    from = piece.index + piece.raw.length;
    replacement = '';
  }
  if (from < length || replacement) edits.push([offset + from, offset + length, replacement]);
}

function rewriteFreeText(text, paths, transform, state) {
  const replacements = paths(text);
  text = transform(replacements, replacements.map(edit => edit[2]));
  for (const stage of [pemEdits, urlEdits]) text = transform(stage(text), ['assistant::redact']);
  transform(tokenEdits(text, state), ['assistant::redact']);
}

function proseEdits(text, offset, paths, substitutions) {
  let tape;
  const length = text.length;
  rewriteFreeText(text, paths, (changes, tags) => {
    if (!changes.length) return text;
    for (const tag of tags) substitutions.add(tag);
    tape = replacePieces(tape ?? text.split('').map((raw, index) => ({ raw, index })), changes, unit => unit);
    text = apply(text, changes);
    return text;
  });
  const edits = [];
  if (tape) originalEdits(tape, length, offset, edits);
  return edits;
}

export function rewriteJson(json, { paths, mask, substitutions, textPolicy, codexArgs, lineageId }, depth = 0) {
  const edits = [];
  const argv = { maskNext: false, previous: -1 };
  strings(json, (raw, index, location) => {
    let text = JSON.parse(raw);
    const field = location.at(-1);
    const isArg = codexArgs && location.length === 2 && location[0] === 'command' && Number.isInteger(field);
    if (isArg) {
      if (field !== argv.previous + 1) argv.maskNext = false;
      argv.previous = field;
    }
    if (!text) return;
    let tape;
    function transform(changes, tags) {
      if (!changes.length) return text;
      for (const tag of tags) substitutions.add(tag);
      tape = replacePieces(tape ?? pieces(raw), changes);
      text = apply(text, changes);
      return text;
    }
    const marker = mask?.(location);
    if (marker) {
      transform([[0, text.length, marker]], [marker]);
    } else {
      const policy = textPolicy?.(location, text);
      // Apply the Rust key test to structured string values without editing the key or its type.
      if (typeof field === 'string' && sensitive(field)) {
        transform([[0, text.length, REDACTED]], ['assistant::redact']);
      } else if (lineageId === text && location.length === 1 && field === 'conversationId' && uuid.test(text.trim())) {
        return;
      } else if (depth === 0 && identifierFields.has(field) && (uuid.test(text) || callIdentifier.test(text))) {
        // Typed provider IDs aren't free text. In particular, masking their UUIDs as
        // hash-like tokens would collapse distinct sessions, calls and parent links.
        return;
      } else if (policy?.lineage && (policy.lineage.kind === 'creation' || uuid.test(policy.lineage.id))) {
        const { start, end, id, kind } = policy.lineage;
        // Redact the surrounding prose and other embedded fields, not the recognized UUID.
        const middle = kind === 'creation'
          ? rewriteJson(text.slice(start, end), { paths, substitutions, lineageId: id }, depth + 1).edits
            .map(([from, to, value]) => [from + start, to + start, value])
          : [];
        transform([
          ...proseEdits(text.slice(0, start), 0, paths, substitutions),
          ...middle,
          ...proseEdits(text.slice(end), end, paths, substitutions),
        ], []);
      } else if ((!isArg || !argv.maskNext) && /^\s*[{[]/.test(text) && embeddedJson(text)) {
        if (depth >= 8) throw new Error('Embedded JSON nesting limit');
        const nested = rewriteJson(text, { paths, substitutions, codexArgs: policy?.codexArgs }, depth + 1);
        transform(nested.edits, []);
      } else {
        rewriteFreeText(text, paths, transform, isArg ? argv : undefined);
      }
    }
    // A nested JSON edit projects only changed spans onto the enclosing string.
    if (tape) originalEdits(tape, raw.length - 2, index + 1, edits);
  });
  return { text: apply(json, edits), edits };
}

function embeddedJson(text) {
  try { JSON.parse(text); return true; } catch { return false; }
}
