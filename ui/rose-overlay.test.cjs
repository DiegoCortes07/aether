const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const vm = require('node:vm');
const harness = readFileSync('ui/subagent-dismiss.test.cjs', 'utf8').split("test('inactive Claude")[0];
const { start, ev, T } = vm.runInNewContext(harness + '\n;({start,ev,T})', { require, console, setImmediate, setTimeout, Date });

// Resolve the class/attribute descendant selectors used by the existing sprite overlays.
function afterShadow(node) {
  const css = readFileSync('ui/style.css', 'utf8').replace(/\/\*[\s\S]*?\*\//g, '');
  const matches = (n, selector) => [...selector.matchAll(/\.([\w-]+)|\[data-([\w-]+)="([^"]*)"\]/g)].every(m =>
    m[1] ? n.className.split(' ').includes(m[1]) : n.dataset[m[2]] === m[3]);
  let best = [-1, -1, 'none'];
  for (const rule of css.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
    const declaration = /box-shadow:\s*([^;]+)/.exec(rule[2]);
    if (!declaration) continue;
    for (const selector of rule[1].split(',')) {
      if (!selector.includes('.mascot') || !selector.trim().endsWith('::after')) continue;
      const parts = selector.trim().replace(/::after$/, '').split(/\s+/);
      let ancestor = node, i = parts.length - 1;
      if (!matches(ancestor, parts[i--])) continue;
      for (; i >= 0; i--) {
        do { ancestor = ancestor.parentNode; } while (ancestor && !matches(ancestor, parts[i]));
        if (!ancestor) break;
      }
      if (i >= 0) continue;
      const priority = [Number(declaration[1].includes('!important')), (selector.match(/[.\[]/g) || []).length];
      if (priority[0] > best[0] || priority[0] === best[0] && priority[1] >= best[1]) {
        best = [...priority, declaration[1].replace(/\s*!important/, '').trim()];
      }
    }
  }
  return best[2];
}

test.skip('Columns rose children suppress provider overlays while native children retain them', async () => {
  for (const agent of ['claude', 'codex', 'agy']) {
    const source = 'gentle-shell';
    const app = await start([ev({ agent, source }), ev({ agent, source, sessionId: 'kid', parentSessionId: 'root', actor: 'work', actorId: 'task', kind: 'permission.request', tool: 'Bash', ts: T })], 'columns');
    const rose = app.view.querySelector('.sc-subcard').querySelector('.mascot');
    assert.equal(rose.dataset.source, source);
    assert.equal(afterShadow(rose), 'none', agent);
    const native = await start([ev({ agent, kind: 'permission.request', tool: 'Bash', ts: T })], 'columns');
    const sprite = native.view.querySelectorAll('.col-head').map(n => n.querySelector('.mascot')).find(n => n?.dataset.agent === agent);
    assert.notEqual(sprite.dataset.source, source);
    assert.notEqual(afterShadow(sprite), 'none', `native ${agent}`);
  }
});
