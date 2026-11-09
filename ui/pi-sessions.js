(() => {
  const $ = id => document.getElementById('sessions-' + id);
  const toggle = $('toggle'), panel = $('panel'), select = $('select');
  const source = $('source'), status = $('status'), load = $('load'), live = $('live');
  const native = window.__TAURI__;
  let token = 0, cursor = null, loading = false;
  const streams = new Map(), sequences = new Map();
  const unknown = 'Sin observador: cobertura desconocida; puede ser necesario recargar Gentle Shell.';
  // D7: a client-mode desktop has no source for live Pi frames, so say that instead of implying they may still arrive.
  const clientNote = 'En modo cliente no hay eventos Pi en vivo; solo se muestran los completados.';
  let clientMode = false;
  function renderLive() {
    live.replaceChildren();
    if (!streams.size) { live.textContent = clientMode ? clientNote : unknown; return; }
    for (const frame of streams.values()) {
      const row = document.createElement('div');
      row.textContent = `${frame.sessionId} · ${frame.kind}${frame.toolName ? ' · ' + frame.toolName : ''} · ${frame.phase}${frame.truncated ? ' · truncado' : ''}\n${frame.text}`;
      const link = document.createElement('button');
      link.type = 'button'; link.className = 'sc-act'; link.textContent = 'Ver historial';
      link.addEventListener('click', () => { select.value = frame.sessionId; if (select.value === frame.sessionId) selectSession(); else status.textContent = 'Sesión no disponible; actualiza la lista.'; });
      row.append(link); live.append(row);
    }
  }
  async function refresh() {
    try {
      const sessions = await native.core.invoke('pi_session_list');
      select.replaceChildren();
      const placeholder = document.createElement('option'); placeholder.value = ''; placeholder.textContent = 'Selecciona una sesión'; select.append(placeholder);
      for (const session of sessions) {
        const option = document.createElement('option'); option.value = session.id;
        option.textContent = `${session.id} · padre: ${session.parentSessionId || session.parent || 'desconocido'}`; select.append(option);
      }
      token++; cursor = null; loading = false; source.textContent = ''; load.disabled = true; status.textContent = '';
    } catch (error) { status.textContent = String(error); }
  }
  async function page() {
    if (!select.value || loading) return;
    const current = token, sessionId = select.value; loading = true; load.disabled = true;
    try {
      const result = await native.core.invoke('pi_session_read', {sessionId, cursor, pageChars: 4000});
      if (current !== token) return;
      source.textContent += result.content; cursor = result.next;
      load.disabled = result.eof || !cursor;
      status.textContent = (result.warnings || []).join('\n');
    } catch (error) { if (current === token) { status.textContent = String(error); load.disabled = false; } }
    finally { if (current === token) loading = false; }
  }
  function selectSession() { token++; cursor = null; loading = false; source.textContent = ''; status.textContent = ''; load.disabled = true; return page(); }
  toggle.addEventListener('click', () => { panel.hidden = !panel.hidden; toggle.setAttribute('aria-expanded', String(!panel.hidden)); });
  $('refresh').addEventListener('click', refresh); select.addEventListener('change', selectSession); load.addEventListener('click', page);
  renderLive();
  if (!native?.core?.invoke || !native?.event?.listen) { status.textContent = 'Sesiones disponibles en la aplicación de escritorio.'; return; }
  const setMode = (view) => { const next = view?.mode === 'client'; if (next !== clientMode) { clientMode = next; renderLive(); } };
  native.event.listen('observer://status', ({payload}) => setMode(payload)).catch(() => {});
  native.core.invoke('observer_status').then(setMode).catch(() => {});
  native.event.listen('pi-live-event', ({payload: frame}) => {
    if (!frame || frame.schema !== 'aether.pi-live/v1' || frame.sequence <= (sequences.get(frame.observerId) || 0)) return;
    sequences.set(frame.observerId, frame.sequence);
    if (frame.phase === 'shutdown') {
      for (const [key, value] of streams) if (value.observerId === frame.observerId) streams.delete(key);
    } else {
      const key = JSON.stringify([frame.observerId, frame.streamId]);
      streams.delete(key); streams.set(key, frame);
      if (streams.size > 64) streams.delete(streams.keys().next().value);
    }
    renderLive();
  }).catch(error => { status.textContent = String(error); });
})();
