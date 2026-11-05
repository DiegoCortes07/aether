// The diff drawer: what a session changed in one file (GitHub style: line numbers, green additions, red
// deletions) and a button that opens the file in the editor. Rust computes the diff and checks every path; this
// only draws what it returns. Everything that comes from the file or from git goes in with textContent.
(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.DiffView = api;
})(typeof window !== 'undefined' ? window : globalThis, function () {
  'use strict';

  const STATE_LABEL = {
    modified: 'modificado', added: 'nuevo', deleted: 'eliminado', untracked: 'nuevo · sin seguimiento de git',
  };
  const STATE_MESSAGE = {
    unchanged: 'Sin cambios sin commitear en este archivo. Si el agente ya los confirmó, el diff está en el historial de git.',
    notRepo: 'Este proyecto no es un repositorio git, así que no hay diff que mostrar.',
    missing: 'El archivo ya no existe y git no lo conocía.',
    binary: 'Archivo binario: no se muestra su contenido.',
    tooLarge: 'El diff es demasiado grande para mostrarlo aquí. Ábrelo en el editor.',
    notUtf8: 'El archivo no está en UTF-8, así que no se puede mostrar aquí. Ábrelo en el editor.',
    filtered: 'Este archivo usa un filtro de git (por ejemplo LFS) y Radar no ejecuta filtros, por seguridad. Ábrelo en el editor.',
    ignored: 'Git ignora este archivo (por ejemplo .env o la salida de una compilación): Radar no muestra su contenido. Ábrelo en el editor si lo necesitas.',
  };
  const SIGN = { add: '+', del: '-' };
  const num = (v) => (typeof v === 'number' && Number.isFinite(v) ? String(v) : '');
  const text = (v) => (typeof v === 'string' ? v : v == null ? '' : String(v));

  /** deps: { el(tag, cls, text), call(name, args) } */
  function create(deps) {
    const { el, call } = deps;
    let token = 0;
    let target = null; // { project, path }
    let current = null; // the diff on screen
    let opener = null;
    let editorBusy = false;

    const node = el('aside', 'dv');
    node.hidden = true;
    node.setAttribute('role', 'dialog');
    node.setAttribute('aria-modal', 'false');
    node.setAttribute('aria-label', 'Cambios del archivo');

    const head = el('header', 'dv-head');
    const title = el('div', 'dv-title');
    const pathNode = el('b', 'dv-path');
    pathNode.title = '';
    const stateNode = el('span', 'dv-state');
    const addNode = el('span', 'dv-add');
    const delNode = el('span', 'dv-del');
    title.append(pathNode, stateNode, addNode, delNode);
    const actions = el('div', 'dv-actions');
    const editor = el('button', 'btn dv-editor', 'Abrir en Editor');
    editor.type = 'button';
    const closeBtn = el('button', 'btn dv-close', 'Cerrar');
    closeBtn.type = 'button';
    closeBtn.setAttribute('aria-label', 'Cerrar el visor de cambios');
    actions.append(editor, closeBtn);
    head.append(title, actions);
    const editorStatus = el('small', 'dv-editor-status');
    editorStatus.setAttribute('aria-live', 'polite');
    const body = el('div', 'dv-body');
    const note = el('small', 'dv-note');
    node.append(head, editorStatus, body, note);

    function message(msg, alert) {
      const p = el('p', 'dv-msg', msg);
      if (alert) p.setAttribute('role', 'alert');
      body.replaceChildren(p);
    }

    function header(d) {
      pathNode.textContent = text(d.path);
      pathNode.title = text(d.path);
      stateNode.textContent = STATE_LABEL[d.state] || '';
      addNode.textContent = d.additions ? `+${d.additions}` : '';
      delNode.textContent = d.deletions ? `−${d.deletions}` : '';
      editor.disabled = d.state === 'missing' || d.state === 'deleted';
    }

    function row(l) {
      const tr = el('tr', 'dv-row');
      tr.dataset.kind = l.kind;
      tr.append(el('td', 'dv-old', num(l.old)), el('td', 'dv-new', num(l.new)), el('td', 'dv-sign', SIGN[l.kind] || ''), el('td', 'dv-code', text(l.text)));
      return tr;
    }

    function render(d) {
      current = d;
      header(d);
      note.textContent = '';
      if (STATE_MESSAGE[d.state]) { message(STATE_MESSAGE[d.state]); return; }
      const hunks = Array.isArray(d.hunks) ? d.hunks : [];
      if (!hunks.length) { message(STATE_MESSAGE.unchanged); return; }
      const parts = [];
      let shown = 0;
      for (const h of hunks) {
        const lines = Array.isArray(h.lines) ? h.lines : [];
        shown += lines.length;
        const table = el('table', 'dv-table');
        const tbody = el('tbody');
        for (const l of lines) tbody.append(row(l));
        table.append(tbody);
        parts.push(el('div', 'dv-hunk', text(h.header)), table);
      }
      body.replaceChildren(...parts);
      if (d.truncated) note.textContent = `Se muestran las primeras ${shown} líneas del diff; el resto no se carga. Ábrelo en el editor para verlo completo.`;
    }

    function open(request) {
      target = { project: request.project, path: request.path };
      opener = request.opener || null;
      const mine = ++token;
      current = null;
      node.hidden = false;
      pathNode.textContent = text(request.path);
      pathNode.title = text(request.path);
      for (const n of [stateNode, addNode, delNode]) n.textContent = '';
      editor.disabled = true;
      editorStatus.textContent = '';
      note.textContent = '';
      message('Cargando cambios…');
      if (closeBtn.focus) closeBtn.focus();
      call('file_diff', { project: target.project, path: target.path }).then((d) => {
        if (mine === token && d && typeof d === 'object') render(d);
      }, (e) => {
        if (mine !== token) return;
        editor.disabled = false;
        message(`No se pudo cargar el diff: ${text(e && e.message || e) || 'error'}`, true);
      });
    }

    function close() {
      if (node.hidden) return;
      token += 1; // an answer still on its way is no longer wanted
      node.hidden = true;
      const back = opener;
      opener = null;
      if (back && back.focus) back.focus();
    }

    async function openInEditor() {
      if (!target || editorBusy) return;
      editorBusy = true;
      editor.disabled = true;
      editorStatus.removeAttribute?.('role');
      const args = { project: target.project, path: target.path };
      if (current && typeof current.firstLine === 'number') args.line = current.firstLine;
      try {
        await call('open_in_editor', args);
        editorStatus.textContent = 'Abriendo en el editor…';
      } catch (e) {
        editorStatus.textContent = text(e && e.message || e) || 'No se pudo abrir el editor.';
        editorStatus.setAttribute('role', 'alert');
      }
      editorBusy = false;
      editor.disabled = !!current && (current.state === 'missing' || current.state === 'deleted');
    }

    editor.addEventListener('click', openInEditor);
    closeBtn.addEventListener('click', close);
    node.addEventListener('keydown', (e) => { if (e && e.key === 'Escape') close(); });

    return { node, open, close, isOpen: () => !node.hidden };
  }

  return { create };
});
