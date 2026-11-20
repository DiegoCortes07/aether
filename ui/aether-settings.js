// AETHER's settings drawer: the autonomy switches, what AETHER noted about alerts on its own, the log of every
// action it took, and wiping its local memory. Rust saves and enforces all of it; this only shows and asks.
// Everything that comes from the machine or the model goes in with textContent (through `el`).
(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.AetherSettings = api;
})(typeof window !== 'undefined' ? window : globalThis, function () {
  'use strict';

  const AUTONOMY = [
    ['enabled', 'Autonomía activada (interruptor general)', 'Apagado, AETHER no hace nada por su cuenta, aunque lo demás esté marcado.'],
    ['investigate', 'Investigar por su cuenta (solo lectura)', 'Puede pedir leer archivos del proyecto (nunca claves ni .env), buscar texto y leer el final de una terminal. Lo que lea se envía al motor de AETHER (DeepSeek o AGY) y queda anotado.'],
    ['proactive', 'Analizar solo las alertas del monitor', 'Cuando salta una alerta, AETHER la estudia y te deja una nota. Gasta cuota del modelo; con límite por hora.'],
    ['autoMessage', 'Enviar mensajes simples a los agentes sin pedirte clic', 'Solo texto corto, sin comandos, enlaces ni nada peligroso. Cada envío queda en el registro.'],
    ['autoSpawn', 'Iniciar agentes sin pedirte clic', 'Programas permitidos, en carpetas donde ya corre una terminal de Radar.'],
    ['autoKill', 'Detener terminales sin pedirte clic', 'Cualquier terminal de Radar, esté colgada o no. Mata el programa y todo lo que inició.'],
    ['autoCreate', 'Crear proyectos nuevos en tus carpetas raíz sin pedirte clic', 'AETHER crea la carpeta con README y git dentro de una raíz de trabajo. Los repositorios de GitHub siempre piden confirmación.'],
  ];
  const AUDIT_ACTION = {
    term_write: 'Escribir en una terminal', term_kill: 'Detener una terminal', term_spawn: 'Iniciar un agente',
    autonomy_settings: 'Cambio de ajustes de autonomía', engine_settings: 'Cambio de motor de AETHER', residency_settings: 'Cambio de residencia de Aether', notify_settings: 'Cambio de avisos de Aether', notification_sent: 'Aviso del sistema', lookup: 'Consulta de solo lectura', create_project: 'Crear un proyecto', create_repo: 'Crear un repositorio', verify_config: 'Cambio de verificación por proyecto',
  };
  const AUDIT_STATUS = {
    ok: 'ejecutada', failed: 'falló', rejected: 'rechazada', expired: 'caducó', tampered: 'bloqueada: no coincidía con la propuesta',
    pending: 'sin confirmar el resultado', blocked: 'bloqueada por seguridad', auto_ok: 'ejecutada automáticamente (sin tu clic)', auto_failed: 'automática: falló',
  };
  // The engine behind AETHER's own answers. The ids are the ones Rust uses; anything else is never drawn.
  const ENGINES = [
    ['auto', 'Automático (DeepSeek si hay clave guardada; si no, AGY)'],
    ['deepseek', 'DeepSeek (API con tu clave)'],
    ['agy', 'AGY'],
    ['claude', 'Claude Code (tu sesión de Claude; solo responde, sin herramientas)'],
    ['openai', 'OpenAI (tu sesión de Codex; solo lectura, sin herramientas)'],
    ['anthropic-api', 'Anthropic API (facturación por clave API)'],
    ['openai-api', 'OpenAI API (facturación por clave API)'],
  ];
  const NOTIFY_HINT = 'Aether te avisa con una notificación del sistema cuando un agente te necesita y no estás mirando la ventana. El texto es solo el agente, el nombre de la carpeta y una frase fija; nunca comandos ni rutas. Como cualquier aviso del sistema, puede verse en la pantalla bloqueada y quedar en el centro de notificaciones. Se calla si la silencias desde la bandeja.';
  const RES_HINT = 'Con la ventana cerrada, Aether sigue en la bandeja del sistema para vigilar tus agentes. Para salir del todo, usa «Salir» en el menú de la bandeja.';
  const ENGINE_NAME = { deepseek: 'DeepSeek', agy: 'AGY', claude: 'Claude Code', openai: 'OpenAI (Codex)',
    'anthropic-api': 'Anthropic API', 'openai-api': 'OpenAI API' };
  const API_CONFIG = { 'anthropic-api': 'API key de Anthropic (/key anthropic o abajo)', 'openai-api': 'API key de OpenAI (/key openai o abajo)' };
  const DIRECT_API_KEYS = [
    ['anthropic', 'API key de Anthropic (Claude)', 'sk-ant-…', 'Se guarda en el Administrador de credenciales de Windows y solo se envía a api.anthropic.com.'],
    ['openai', 'API key de OpenAI', 'sk-proj-…', 'Se guarda en el Administrador de credenciales de Windows y solo se envía a api.openai.com.'],
  ];
  const ENGINE_HINT = 'Lo que AETHER lee de tus proyectos y terminales se envía al motor que elijas, para que pueda responderte. Con el respaldo activo, si el motor falla se prueba con el otro una sola vez y AETHER te lo dice.';
  const engineName = (id) => ENGINE_NAME[id] || '';
  /** One sentence for an answer that came from the other engine; empty when it did not. */
  function hopNotice(e) {
    const from = engineName(e && e.fellBackFrom), to = engineName(e && e.engine);
    if (!from || !to) return '';
    const why = str(e.reason).trim();
    return `${from} no respondió${why ? ` (${why})` : ''}. Respondió ${to}.`;
  }
  /** Who answers now, and what happens when the chosen engine cannot. */
  function engineLine(i) {
    if (!i || typeof i !== 'object') return '';
    const now = engineName(i.effective);
    if (i.engine === 'deepseek' && !i.deepseekReady) {
      return i.fallback ? 'DeepSeek no tiene clave guardada: responde AGY como respaldo.' : 'DeepSeek no tiene clave guardada y el respaldo está apagado: AETHER no podrá responder.';
    }
    const api = Object.hasOwn(API_CONFIG, i.engine) ? API_CONFIG[i.engine] : '';
    if (api) {
      const fallback = i.fallback ? `Respaldo: ${i.deepseekReady ? 'DeepSeek' : 'AGY'}.` : 'Sin respaldo.';
      return `Motor elegido: ${now}. Requiere ${api}. ${fallback}`;
    }
    return now ? `Ahora responde: ${now}.` : '';
  }

  const LEDGER_HINT = 'Es una señal de uso, no de calidad: solo cuenta las veces que marcaste «Me sirvió».';
  const LEDGER_FAILED = 'No se pudo leer el contador.';
  const ledgerLine = (n) => `Aether cambió tu decisión ${n} ${n === 1 ? 'vez' : 'veces'}.`;

  const MEM_LABEL = 'Borrar la memoria local de AETHER';
  const MEM_EMPTY = 'Sin datos: todavía no hay proyectos recordados.';
  const MEM_HINT = 'La memoria de proyectos guarda metadatos y rutas de archivos. La evidencia local guarda campos estructurados de herramientas y extractos cortos enmascarados, sin logs completos y sin texto libre de conversaciones en ese almacén. Límite predeterminado: 20.000 filas y 30 días; se depura al incorporar nueva evidencia. Los recibos de verificación guardan el veredicto, el comando, la duración y un extracto enmascarado de hasta 300 caracteres, sin la salida completa, junto con la sesión, el agente, la carpeta del proyecto, el commit y la huella del árbol. Límite: 2.000 recibos y 90 días; se depuran al guardar un recibo nuevo. Los recibos de verificación se borran con la memoria local. La evidencia de herramientas se borra con la memoria local, junto con el historial del chat de AETHER. Los ajustes y las carpetas raíz se conservan.';

  const VP_HINT = 'AETHER solo verifica los proyectos que actives aquí. Ejecuta el comando que confirmes en una copia del proyecto, con tus permisos, sin aislamiento de red: no es un sandbox. Revisa el comando antes de activarlo.';
  const DS_HINT = 'Pega tu API key de DeepSeek para ver cuánto saldo te queda. Se guarda en el Administrador de credenciales de Windows, se envía solo a api.deepseek.com y esta pantalla no vuelve a mostrarla.';
  const DS_ERROR = {
    unauthorized: 'DeepSeek rechazó la clave. Revisa que esté completa y activa.',
    network: 'Sin conexión con DeepSeek; se reintentará.',
    rate_limited: 'Demasiadas consultas a DeepSeek; espera un momento.',
    unexpected: 'DeepSeek devolvió una respuesta inesperada.',
    store: 'No se pudo leer el Administrador de credenciales de Windows.',
  };
  const money = (n, currency) => (currency === 'USD' ? `$${n.toFixed(2)} USD` : `${n.toFixed(2)} ${currency}`);
  /** One plain sentence for a balance report from Rust; empty when there is nothing to say. */
  function balanceLine(r) {
    if (!r || typeof r !== 'object') return '';
    if (r.state === 'ok' && Number.isFinite(r.total)) {
      return r.available ? `Saldo: ${money(r.total, r.currency)}.` : 'Saldo agotado: DeepSeek no permite más llamadas.';
    }
    if (r.state === 'error') return DS_ERROR[r.reason] || DS_ERROR.unexpected;
    return '';
  }

  const str = (v) => (typeof v === 'string' ? v : v == null ? '' : String(v));
  const arr = (v) => (Array.isArray(v) ? v : []);
  /** The last segment of a stored project key, for a label short enough to read in the drawer. */
  const shortName = (key) => {
    const parts = str(key).split(/[\\/]+/).filter(Boolean);
    return parts.length ? parts[parts.length - 1] : str(key);
  };
  const stamp = (ts) => {
    const d = new Date(Number(ts) || 0);
    if (!Number.isFinite(d.getTime()) || !ts) return '';
    const p = (n) => String(n).padStart(2, '0');
    return `${p(d.getDate())}/${p(d.getMonth() + 1)} ${p(d.getHours())}:${p(d.getMinutes())}`;
  };

  /** deps: { el, call(name, args), getNotes() -> [{ headline, ts, error, observed[], interpretation[], lookups, auto }], onMemoryCleared() } */
  function create(deps) {
    const { el, call } = deps;
    const u = { autoBoxes: {} };
    const s = { auditOpen: false, built: false };
    let dsHas = false;
    let autoLoad = 0, auditReq = 0, memArmed = false, memArm = 0, memLoad = 0, memProjects = [];
    let vpConfig = [], vpFailed = false, vpLoaded = false, vpReq = 0;
    const vpUi = {};

    function build() {
      u.node = el('section', 'ae-drawer'); u.node.hidden = true;
      u.node.setAttribute('aria-label', 'Ajustes de AETHER');

      const auto = el('div', 'ae-set');
      auto.append(el('h3', '', 'Autonomía de AETHER'));
      for (const [key, label, hint] of AUTONOMY) {
        const row = el('label', '');
        const box = el('input', ''); box.type = 'checkbox'; box.dataset.key = key;
        box.addEventListener('change', saveAutonomy);
        u.autoBoxes[key] = box;
        const text = el('span', ''); text.append(el('span', '', label), el('div', 'ae-hint', hint));
        row.append(box, text);
        auto.append(row);
      }
      u.autoStatus = el('small', 'ae-hint');
      u.autoStatus.setAttribute('aria-live', 'polite');
      auto.append(u.autoStatus);

      u.notes = el('div', 'ae-set'); u.notes.hidden = true;

      const log = el('div', 'ae-set');
      u.auditBtn = el('button', 'btn ae-headbtn', 'Ver registro de acciones'); u.auditBtn.type = 'button'; u.auditBtn.setAttribute('aria-expanded', 'false');
      u.auditBtn.addEventListener('click', toggleAudit);
      u.auditList = el('div', 'ae-audit'); u.auditList.hidden = true;
      log.append(u.auditBtn, u.auditList);

      const mem = el('div', 'ae-set');
      mem.append(el('h3', '', 'Memoria local'), el('small', 'ae-hint', MEM_HINT));
      u.memList = el('div', 'ae-mem-list');
      mem.append(u.memList);
      u.memClear = el('button', 'ae-danger', MEM_LABEL); u.memClear.type = 'button';
      u.memClear.addEventListener('click', onMemoryClear);
      u.memConvo = el('button', 'btn ae-mem-convo', 'Olvidar conversación con AETHER'); u.memConvo.type = 'button';
      u.memConvo.addEventListener('click', onConversationForget);
      u.memStatus = el('small', 'ae-hint'); u.memStatus.setAttribute('aria-live', 'polite');
      mem.append(
        el('small', 'ae-hint', 'El registro de acciones se conserva aunque borres la memoria.'),
        u.memClear, el('small', 'ae-hint', 'Olvidar la conversación borra las líneas guardadas de este chat; los proyectos recordados siguen igual.'),
        u.memConvo, u.memStatus,
      );

      const eng = el('div', 'ae-set');
      eng.append(el('h3', '', 'Motor de AETHER'), el('small', 'ae-hint', ENGINE_HINT));
      u.enginePick = el('select', 'ae-engine-pick'); u.enginePick.setAttribute('aria-label', 'Motor de AETHER');
      for (const [id, label] of ENGINES) { const o = el('option', '', label); o.value = id; u.enginePick.append(o); }
      u.enginePick.addEventListener('change', saveEngine);
      const fbRow = el('label', '');
      u.engineFb = el('input', 'ae-engine-fallback'); u.engineFb.type = 'checkbox'; u.engineFb.checked = true;
      u.engineFb.addEventListener('change', saveEngine);
      fbRow.append(u.engineFb, el('span', '', 'Si el motor falla, probar con el otro'));
      u.engineStatus = el('small', 'ae-hint ae-engine-status'); u.engineStatus.setAttribute('aria-live', 'polite');
      eng.append(u.enginePick, fbRow, u.engineStatus);

      const res = el('div', 'ae-set');
      res.append(el('h3', '', 'Segundo plano'), el('small', 'ae-hint', RES_HINT));
      u.resTray = el('input', 'ae-res-tray'); u.resTray.type = 'checkbox'; u.resTray.checked = true; u.resTray.disabled = true;
      u.resTray.addEventListener('change', saveResidency);
      const trayRow = el('label', '');
      trayRow.append(u.resTray, el('span', '', 'Al cerrar, seguir en la bandeja'));
      u.resAuto = el('input', 'ae-res-autostart'); u.resAuto.type = 'checkbox'; u.resAuto.checked = false; u.resAuto.disabled = true;
      u.resAuto.addEventListener('change', saveResidency);
      const autoRow = el('label', '');
      const autoText = el('span', ''); autoText.append(el('span', '', 'Abrir Aether al iniciar sesión'), el('div', 'ae-hint', 'Es opcional y está desactivado por defecto. Se puede quitar aquí en cualquier momento.'));
      autoRow.append(u.resAuto, autoText);
      u.resStatus = el('small', 'ae-hint ae-res-status'); u.resStatus.setAttribute('aria-live', 'polite');
      res.append(trayRow, autoRow, u.resStatus);

      const notif = el('div', 'ae-set');
      notif.append(el('h3', '', 'Avisos'), el('small', 'ae-hint', NOTIFY_HINT));
      u.notifyOn = el('input', 'ae-notify-on'); u.notifyOn.type = 'checkbox'; u.notifyOn.checked = true; u.notifyOn.disabled = true;
      u.notifyOn.addEventListener('change', saveNotify);
      const onRow = el('label', '');
      onRow.append(u.notifyOn, el('span', '', 'Avisarme cuando un agente me necesite'));
      u.notifyPer = el('input', 'ae-notify-per-hour'); u.notifyPer.type = 'number'; u.notifyPer.value = '6'; u.notifyPer.disabled = true;
      u.notifyPer.setAttribute('min', '1'); u.notifyPer.setAttribute('max', '60'); u.notifyPer.setAttribute('aria-label', 'Máximo de avisos por hora');
      u.notifyPer.addEventListener('change', saveNotify);
      const perRow = el('label', '');
      perRow.append(el('span', '', 'Máximo de avisos por hora'), u.notifyPer);
      u.notifyStatus = el('small', 'ae-hint ae-notify-status'); u.notifyStatus.setAttribute('aria-live', 'polite');
      u.covStatus = el('small', 'ae-hint ae-notify-cov-status'); u.covStatus.setAttribute('aria-live', 'polite');
      u.covList = el('div', 'ae-notify-coverage');
      notif.append(onRow, perRow, u.notifyStatus, el('small', 'ae-hint', 'Qué avisa cada agente:'), u.covList, u.covStatus);
      const digest = el('div', 'ae-digest-coverage');
      u.digestList = el('div', 'ae-digest-cov-list'); u.digestList.setAttribute('aria-live', 'polite');
      digest.append(el('h3', '', 'Cobertura del digest'), u.digestList,
        el('small', 'ae-hint', 'Última cobertura de los flujos observados; no garantiza todas las sesiones ni su frescura. Sin datos no equivale a cero fallos.'));
      notif.append(digest);
      renderDigest(null);

      const util = el('div', 'ae-set');
      u.ledger = el('div', 'ae-ledger-count'); u.ledger.setAttribute('aria-live', 'polite');
      util.append(el('h3', '', 'Utilidad de Aether'), u.ledger, el('small', 'ae-hint', LEDGER_HINT));

      const ds = el('div', 'ae-set');
      ds.append(el('h3', '', 'Saldo de DeepSeek'), el('small', 'ae-hint', DS_HINT));
      u.dsKey = el('input', 'ae-ds-key'); u.dsKey.type = 'password';
      u.dsKey.setAttribute('autocomplete', 'off'); u.dsKey.setAttribute('spellcheck', 'false');
      u.dsKey.setAttribute('aria-label', 'API key de DeepSeek'); u.dsKey.setAttribute('placeholder', 'sk-…');
      u.dsSave = el('button', 'btn ae-ds-save', 'Guardar clave'); u.dsSave.type = 'button';
      u.dsSave.addEventListener('click', saveDsKey);
      u.dsClear = el('button', 'btn ae-ds-clear', 'Quitar clave'); u.dsClear.type = 'button'; u.dsClear.disabled = true;
      u.dsClear.addEventListener('click', clearDsKey);
      u.dsStatus = el('small', 'ae-hint ae-ds-status'); u.dsStatus.setAttribute('aria-live', 'polite');
      ds.append(u.dsKey, u.dsSave, u.dsClear, u.dsStatus);

      const apiKeys = el('div', 'ae-set');
      apiKeys.append(el('h3', '', 'Claves de API directa (Anthropic y OpenAI)'));
      u.apiKeyUi = {};
      for (const [provider, title, placeholder, hint] of DIRECT_API_KEYS) {
        const row = el('div', 'ae-api-key-row');
        const input = el('input', `ae-api-key ae-api-key-${provider}`);
        input.type = 'password';
        input.setAttribute('autocomplete', 'off'); input.setAttribute('spellcheck', 'false');
        input.setAttribute('aria-label', title); input.setAttribute('placeholder', placeholder);
        const save = el('button', 'btn', 'Guardar clave'); save.type = 'button';
        const clear = el('button', 'btn', 'Quitar clave'); clear.type = 'button'; clear.disabled = true;
        const status = el('small', 'ae-hint'); status.setAttribute('aria-live', 'polite');
        u.apiKeyUi[provider] = { input, save, clear, status, has: false };
        save.addEventListener('click', () => saveApiKey(provider));
        clear.addEventListener('click', () => clearApiKey(provider));
        row.append(el('strong', '', title), el('small', 'ae-hint', hint), input, save, clear, status);
        apiKeys.append(row);
      }

      const vp = el('div', 'ae-set');
      vp.append(el('h3', '', 'Verificación por proyecto'), el('small', 'ae-hint', VP_HINT));
      u.vpList = el('div', 'ae-vp-list');
      u.vpStatus = el('small', 'ae-hint ae-vp-status'); u.vpStatus.setAttribute('aria-live', 'polite');
      vp.append(u.vpList, u.vpStatus);

      u.node.append(auto, eng, res, notif, util, ds, apiKeys, vp, u.notes, log, mem);
      s.built = true;
    }

    // ---- engine: the choice is Rust's; this only asks and shows what came back ------------------------------
    let engLoad = 0;
    function renderEngine(info, extra) {
      if (ENGINES.some(([id]) => id === info.engine)) u.enginePick.value = info.engine;
      u.engineFb.checked = !!info.fallback;
      u.enginePick.disabled = false; u.engineFb.disabled = false;
      u.engineStatus.textContent = `${engineLine(info)}${extra ? ` ${extra}` : ''}`.trim();
    }
    async function loadEngine() {
      const my = ++engLoad;
      try {
        const info = await call('aether_engine_get');
        if (my === engLoad) renderEngine(info, '');
      } catch (e) {
        if (my !== engLoad) return;
        u.engineStatus.textContent = 'No disponible en esta versión.';
        u.enginePick.disabled = true; u.engineFb.disabled = true;
      }
    }
    async function saveEngine() {
      const my = ++engLoad;
      try {
        const info = await call('aether_engine_set', { engine: u.enginePick.value, fallback: !!u.engineFb.checked });
        if (my === engLoad) { renderEngine(info || {}, 'Guardado. El cambio queda en el registro de acciones.'); refreshAudit(); }
      } catch (e) {
        if (my !== engLoad) return;
        const msg = 'No se pudo guardar: ' + (str(e && e.message || e) || 'error');
        try { renderEngine(await call('aether_engine_get'), msg); } catch (_) { u.engineStatus.textContent = msg; }
      }
    }

    // ---- residency: Rust stores and applies it; this only asks, shows and sends both values ---------------------
    let resSaved = { closeToTray: true, autostart: false };
    let resLoad = 0;
    const bool = (v, fallback) => (typeof v === 'boolean' ? v : fallback);
    function renderResidency(v, message) {
      resSaved = { closeToTray: bool(v && v.closeToTray, true), autostart: bool(v && v.autostart, false) };
      u.resTray.checked = resSaved.closeToTray; u.resAuto.checked = resSaved.autostart;
      u.resTray.disabled = false; u.resAuto.disabled = false;
      u.resStatus.textContent = message || '';
    }
    async function loadResidency() {
      const my = ++resLoad;
      try {
        const v = await call('residency_get');
        if (my === resLoad) renderResidency(v, '');
      } catch (_) {
        if (my !== resLoad) return;
        u.resTray.disabled = true; u.resAuto.disabled = true;
        u.resStatus.textContent = 'No se pudo leer el ajuste.';
      }
    }
    async function saveResidency() {
      const my = ++resLoad;
      try {
        const v = await call('residency_set', { settings: { closeToTray: !!u.resTray.checked, autostart: !!u.resAuto.checked } });
        if (my === resLoad) { renderResidency(v, 'Guardado. El cambio queda en el registro de acciones.'); refreshAudit(); }
      } catch (_) {
        // Never the raw error: it can carry a path or a secret. Show what is really stored.
        if (my === resLoad) renderResidency(resSaved, 'No se pudo guardar el ajuste.');
      }
    }

    // ---- notifications: Rust stores and applies it; this only asks, shows and sends both values --------------------
    let notifySaved = { enabled: true, perHour: 6 };
    let notifyLoad = 0;
    const perHourOf = (v) => (typeof v === 'number' && Number.isInteger(v) && v >= 1 && v <= 60 ? v : 6);
    function renderNotify(v, message) {
      notifySaved = { enabled: typeof (v && v.enabled) === 'boolean' ? v.enabled : true, perHour: perHourOf(v && v.perHour) };
      u.notifyOn.checked = notifySaved.enabled; u.notifyPer.value = String(notifySaved.perHour);
      u.notifyOn.disabled = false; u.notifyPer.disabled = false;
      u.notifyStatus.textContent = message || '';
    }
    async function loadNotify() {
      const my = ++notifyLoad;
      try {
        const v = await call('notify_get');
        if (my === notifyLoad) renderNotify(v, '');
      } catch (_) {
        if (my !== notifyLoad) return;
        u.notifyOn.disabled = true; u.notifyPer.disabled = true;
        u.notifyStatus.textContent = 'No se pudo leer el ajuste.';
      }
    }
    async function saveNotify() {
      const typed = u.notifyPer.value;
      const perHour = /^[0-9]+$/.test(String(typed).trim()) ? Number(typed) : NaN;
      if (!(perHour >= 1 && perHour <= 60)) { renderNotify(notifySaved, 'Escribe un número entero entre 1 y 60.'); return; }
      const my = ++notifyLoad;
      try {
        const v = await call('notify_set', { settings: { enabled: !!u.notifyOn.checked, perHour } });
        if (my === notifyLoad) { renderNotify(v, 'Guardado. El cambio queda en el registro de acciones.'); refreshAudit(); }
      } catch (_) {
        // Never the raw error: it can carry a path or a secret. Show what is really stored.
        if (my === notifyLoad) renderNotify(notifySaved, 'No se pudo guardar el ajuste.');
      }
    }

    // ---- coverage: which notices each agent can really give (Rust says it; this only words it) ------------------
    const joinEs = (parts) => (parts.length < 2 ? parts.join('') : `${parts.slice(0, -1).join(', ')} y ${parts[parts.length - 1]}`);
    function coverageLine(row) {
      const label = str(row.label) || str(row.agent) || 'Agente';
      const gives = [];
      if (row.blocked === true) gives.push('bloqueos');
      if (row.finished === true) gives.push('turnos terminados');
      if (row.loops === 'yes') gives.push('bucles');
      if (row.quota === true) gives.push('cuota casi agotada');
      const lacks = [];
      if (row.blocked !== true) lacks.push('bloqueos');
      if (row.quota !== true) lacks.push('cuota');
      const parts = [];
      if (lacks.length) parts.push(`No reporta ${lacks.join(' ni ')}`);
      if (row.loops === 'no') parts.push('no reporta bucles');
      else if (row.loops !== 'yes') parts.push('los bucles aún no se han medido');
      const head = gives.length ? `${label}: avisa de ${joinEs(gives)}.` : `${label}: todavía no avisa de nada.`;
      if (!parts.length) return head;
      const tail = parts.join('; ');
      return `${head} ${tail.charAt(0).toUpperCase()}${tail.slice(1)}.`;
    }
    let covLoad = 0;
    async function loadCoverage() {
      const my = ++covLoad;
      try {
        const rows = arr(await call('notify_coverage')).filter((r) => r && typeof r === 'object' && !Array.isArray(r)).slice(0, 8);
        if (my !== covLoad) return;
        u.covList.replaceChildren(...rows.map((r) => el('div', 'ae-notify-cov-row', coverageLine(r))));
        u.covStatus.textContent = rows.length ? '' : 'Sin datos de cobertura todavía.';
      } catch (_) {
        if (my !== covLoad) return;
        u.covList.replaceChildren();
        u.covStatus.textContent = 'No se pudo leer qué avisos da cada agente.';
      }
    }

    // Digest evidence is separate from notification capabilities. Never render provider text.
    function renderDigest(value) {
      const sources = arr(value && value.sources);
      const labels = { complete: 'Completo', partial: 'Parcial', limited: 'Limitado', stalled: 'Atascado', unavailable: 'No disponible' };
      const harnesses = [['claude', 'Claude Code'], ['codex', 'Codex'], ['pi', 'Pi / Gentle Shell'], ['opencode', 'OpenCode'], ['agy', 'Antigravity']];
      u.digestList.replaceChildren(...harnesses.map(([source, name]) => {
        const row = sources.find((r) => r && r.source === source);
        const known = row && typeof row.status === 'string' && Object.hasOwn(labels, row.status) && Number.isSafeInteger(row.observedStreams) && row.observedStreams > 0;
        const text = known ? `${labels[row.status]} · ${row.observedStreams} flujos observados` : 'Sin datos · sin cobertura observada';
        return el('div', 'ae-digest-cov-row', `${name}: ${text}`);
      }));
    }
    let digestLoad = 0;
    async function loadDigestCoverage() {
      const my = ++digestLoad;
      renderDigest(null);
      try {
        const value = await call('digest_coverage');
        if (my === digestLoad) renderDigest(value);
      } catch (_) { if (my === digestLoad) renderDigest(null); }
    }

    // ---- ledger: how many times the user said «Me sirvió»; Rust counts, this only words it -------------------
    let ledgerLoad = 0;
    async function loadLedger() {
      const my = ++ledgerLoad;
      let text;
      try {
        const n = await call('ledger_count');
        text = typeof n === 'number' && Number.isSafeInteger(n) && n >= 0 ? ledgerLine(n) : LEDGER_FAILED;
      } catch (_) { text = LEDGER_FAILED; }
      if (my === ledgerLoad) u.ledger.textContent = text;
    }

    // ---- DeepSeek key: handed to Rust once and wiped from the field right away -----------------------------
    function renderDs(extra) {
      u.dsStatus.textContent = `${dsHas ? 'Clave guardada.' : 'Sin clave guardada.'}${extra ? ` ${extra}` : ''}`;
      u.dsClear.disabled = !dsHas;
    }
    async function loadDsKey() {
      try { dsHas = !!(await call('deepseek_key_status')); renderDs(''); }
      catch (e) { u.dsStatus.textContent = 'No disponible en esta versión.'; u.dsSave.disabled = true; u.dsClear.disabled = true; }
    }
    async function saveDsKey() {
      const key = u.dsKey.value.trim();
      u.dsKey.value = '';
      if (!key) { u.dsStatus.textContent = 'Pega tu clave de API antes de guardar.'; return; }
      u.dsSave.disabled = true;
      try { await call('deepseek_key_set', { key }); }
      catch (e) { u.dsStatus.textContent = 'No se guardó la clave: ' + (str(e && e.message || e) || 'error'); u.dsSave.disabled = false; return; }
      dsHas = true; renderDs('Consultando saldo…'); loadEngine();
      try { renderDs(balanceLine(await call('get_deepseek_balance', { refresh: true }))); }
      catch (e) { renderDs('Guardada, pero no se pudo consultar el saldo ahora.'); }
      u.dsSave.disabled = false;
    }
    async function clearDsKey() {
      u.dsClear.disabled = true;
      try { await call('deepseek_key_clear'); dsHas = false; renderDs(''); loadEngine(); }
      catch (e) { u.dsClear.disabled = !dsHas; u.dsStatus.textContent = 'No se pudo quitar la clave: ' + (str(e && e.message || e) || 'error'); }
    }

    // ---- Direct API keys (Anthropic / OpenAI): handed to Rust once and wiped from the field right away -----
    function renderApiKey(provider, extra) {
      const slot = u.apiKeyUi[provider];
      if (!slot) return;
      slot.status.textContent = `${slot.has ? 'Clave guardada.' : 'Sin clave guardada.'}${extra ? ` ${extra}` : ''}`;
      slot.clear.disabled = !slot.has;
    }
    async function loadApiKeys() {
      for (const [provider] of DIRECT_API_KEYS) {
        const slot = u.apiKeyUi[provider];
        try { slot.has = !!(await call('api_key_status', { provider })); renderApiKey(provider, ''); }
        catch (_) { slot.status.textContent = 'No disponible en esta versión.'; slot.save.disabled = true; slot.clear.disabled = true; }
      }
    }
    async function saveApiKey(provider) {
      const slot = u.apiKeyUi[provider];
      const key = slot.input.value.trim();
      slot.input.value = '';
      if (!key) { slot.status.textContent = 'Pega tu clave de API antes de guardar.'; return; }
      slot.save.disabled = true;
      try { await call('api_key_set', { provider, key }); slot.has = true; renderApiKey(provider, ''); loadEngine(); }
      catch (e) { slot.status.textContent = 'No se guardó la clave: ' + (str(e && e.message || e) || 'error'); }
      slot.save.disabled = false;
    }
    async function clearApiKey(provider) {
      const slot = u.apiKeyUi[provider];
      slot.clear.disabled = true;
      try { await call('api_key_clear', { provider }); slot.has = false; renderApiKey(provider, ''); loadEngine(); }
      catch (e) { slot.clear.disabled = !slot.has; slot.status.textContent = 'No se pudo quitar la clave: ' + (str(e && e.message || e) || 'error'); }
    }

    // ---- autonomy ------------------------------------------------------------------------------------------
    function renderAutonomy(cfg) {
      for (const [key] of AUTONOMY) {
        u.autoBoxes[key].checked = !!(cfg && cfg[key]);
        if (key !== 'enabled') u.autoBoxes[key].disabled = !(cfg && cfg.enabled);
      }
    }
    async function loadAutonomy(keepStatus) {
      const my = ++autoLoad;
      try {
        const cfg = await call('jarvis_settings_get');
        if (my === autoLoad) { renderAutonomy(cfg); if (!keepStatus) u.autoStatus.textContent = ''; }
      } catch (e) { /* older backend: everything stays off */ }
    }
    async function saveAutonomy() {
      const cfg = {};
      for (const [key] of AUTONOMY) cfg[key] = !!u.autoBoxes[key].checked;
      const my = ++autoLoad;
      try {
        const saved = await call('jarvis_settings_set', { settings: cfg });
        if (my === autoLoad) { renderAutonomy(saved || cfg); u.autoStatus.textContent = 'Guardado. El cambio queda en el registro de acciones.'; }
        refreshAudit();
      } catch (e) {
        if (my === autoLoad) { u.autoStatus.textContent = 'No se pudo guardar: ' + (str(e && e.message || e) || 'error'); loadAutonomy(true); }
      }
    }

    // ---- notes AETHER left about alerts ------------------------------------------------------------------
    function renderNotes() {
      if (!s.built) return;
      const list = arr(deps.getNotes ? deps.getNotes() : []);
      u.notes.hidden = !list.length;
      if (!list.length) { u.notes.replaceChildren(); return; }
      const rows = list.map((n) => {
        const row = el('div', 'ae-note-row');
        const head = el('div', 'ae-note-head');
        head.append(el('b', '', n.headline), el('span', 'ae-when', stamp(n.ts)));
        row.append(head);
        if (n.error) row.append(el('small', 'ae-hint', `No pudo analizarlo: ${n.error}`));
        for (const t of arr(n.observed)) row.append(el('div', '', `✓ ${t}`));
        for (const t of arr(n.interpretation)) row.append(el('div', 'ae-hint', `~ ${t}`));
        if (n.lookups) row.append(el('small', 'ae-hint', `Investigó ${n.lookups} ${n.lookups === 1 ? 'cosa' : 'cosas'} por su cuenta (solo lectura).`));
        if (n.auto) row.append(el('small', 'ae-hint', n.auto));
        return row;
      });
      u.notes.replaceChildren(el('h3', '', 'Notas de AETHER'), ...rows);
    }

    // ---- audit log -----------------------------------------------------------------------------------------
    function renderAudit(list, failed) {
      if (failed) { u.auditList.replaceChildren(el('small', 'ae-hint', 'No se pudo leer el registro de acciones.')); return; }
      if (!list.length) { u.auditList.replaceChildren(el('small', 'ae-hint', 'Aún no hay acciones registradas.')); return; }
      u.auditList.replaceChildren(...list.map((e) => {
        const row = el('div', 'ae-audit-row');
        row.dataset.status = str(e.executionStatus);
        const body = el('div', '');
        body.append(
          el('b', '', AUDIT_ACTION[e.actionKind] || str(e.actionKind)), el('span', '', ` · ${AUDIT_STATUS[e.executionStatus] || str(e.executionStatus)}`),
          el('div', 'ae-hint', `${e.approvedByUser ? 'Autorizada por ti' : 'Sin autorización'} · ${str(e.targetSession)}`),
        );
        if (str(e.payload)) body.append(el('div', 'ae-hint', str(e.payload)));
        row.append(el('span', 'ae-when', stamp(e.timestamp)), body);
        return row;
      }));
    }
    async function loadAudit() {
      const my = ++auditReq;
      let list = [], failed = false;
      try { list = arr(await call('action_audit', { limit: 50 })).filter((e) => e && typeof e === 'object'); } catch (e) { failed = true; }
      if (my === auditReq && s.auditOpen) renderAudit(list, failed);
    }
    function refreshAudit() { if (s.auditOpen) loadAudit(); }
    function toggleAudit() {
      s.auditOpen = !s.auditOpen;
      u.auditList.hidden = !s.auditOpen;
      u.auditBtn.textContent = s.auditOpen ? 'Ocultar registro de acciones' : 'Ver registro de acciones';
      u.auditBtn.setAttribute('aria-expanded', String(s.auditOpen));
      if (s.auditOpen) loadAudit();
    }

    // ---- per-project verification: opt-in, one project at a time; Rust stores, validates and enforces it -------
    // Rows are the union of the remembered projects and the stored configurations. Nothing is enabled without the
    // second click on the exact command.
    const vpKey = (p) => str(p).replace(/\\/g, '/').toLowerCase();
    function vpState(key) { return vpUi[key] || (vpUi[key] = { value: null, sugg: null, suggBusy: false, confirm: null, busy: false, msg: '' }); }
    function vpRowsData() {
      const cfgByKey = new Map(vpConfig.map((c) => [vpKey(c.project), c]));
      const seen = new Set();
      const rows = [];
      for (const p of memProjects) {
        const key = vpKey(p.projectKey);
        if (!str(p.projectKey) || seen.has(key)) continue;
        seen.add(key);
        const cfg = cfgByKey.get(key);
        rows.push({ key, project: cfg ? cfg.project : str(p.projectKey), cfg });
      }
      for (const c of vpConfig) {
        const key = vpKey(c.project);
        if (seen.has(key)) continue;
        seen.add(key);
        rows.push({ key, project: c.project, cfg: cfgByKey.get(key) });
      }
      return rows;
    }
    function renderVerify() {
      if (!s.built) return;
      if (vpFailed) { u.vpList.replaceChildren(el('small', 'ae-hint', 'No se pudo leer la configuración')); return; }
      if (!vpLoaded) { u.vpList.replaceChildren(); return; }
      const data = vpRowsData();
      if (!data.length) { u.vpList.replaceChildren(el('small', 'ae-hint', 'Aún no hay proyectos para verificar.')); return; }
      u.vpList.replaceChildren(...data.map(vpRow));
    }
    function vpRow({ key, project, cfg }) {
      const st = vpState(key);
      const on = !!(cfg && cfg.enabled);
      const row = el('div', 'ae-vp-row');
      row.dataset.project = project;
      const name = el('div', 'ae-vp-name', shortName(project)); name.setAttribute('title', project);
      row.append(name, el('div', 'ae-vp-state', on ? `Activada · ${str(cfg.command)}` : 'Desactivada'));
      if (st.msg) row.append(el('div', 'ae-vp-msg', st.msg));
      if (on) {
        const off = el('button', 'btn ae-vp-off', 'Desactivar'); off.type = 'button'; off.disabled = st.busy;
        off.addEventListener('click', () => vpSet(key, project, str(cfg.command), false, off));
        const actions = el('div', 'ae-vp-actions'); actions.append(off);
        row.append(actions);
        return row;
      }
      const field = el('input', 'ae-vp-cmd'); field.type = 'text';
      field.setAttribute('aria-label', `Comando de verificación de ${shortName(project)}`);
      field.value = st.value != null ? st.value : (cfg ? str(cfg.command) : '');
      const activate = el('button', 'btn ae-vp-activate', 'Activar'); activate.type = 'button';
      activate.disabled = !field.value.trim() || st.busy;
      field.addEventListener('input', () => { st.value = field.value; activate.disabled = !field.value.trim() || st.busy; });
      activate.addEventListener('click', () => {
        const cmd = field.value.trim();
        if (!cmd || st.busy) return;
        st.value = field.value; st.confirm = cmd; st.msg = '';
        renderVerify();
      });
      const pick = el('button', 'btn ae-vp-pick', 'Elegir comando'); pick.type = 'button'; pick.disabled = st.suggBusy;
      pick.addEventListener('click', () => vpSuggest(key, project));
      const actions = el('div', 'ae-vp-actions'); actions.append(pick);
      row.append(actions, field);
      if (st.sugg) {
        if (!st.sugg.length) row.append(el('small', 'ae-hint', 'Sin sugerencias: escribe el comando completo'));
        else {
          const box = el('div', 'ae-vp-actions');
          for (const cmd of st.sugg) {
            const b = el('button', 'btn ae-vp-suggest', cmd); b.type = 'button';
            b.addEventListener('click', () => { st.value = cmd; renderVerify(); });
            box.append(b);
          }
          row.append(box);
        }
      }
      if (st.confirm) {
        const confirm = el('button', 'btn ae-vp-confirm', 'Confirmar y activar'); confirm.type = 'button'; confirm.disabled = st.busy;
        confirm.addEventListener('click', () => vpSet(key, project, st.confirm, true, confirm));
        const cancel = el('button', 'ae-vp-cancel', 'Cancelar'); cancel.type = 'button';
        cancel.addEventListener('click', () => { st.confirm = null; renderVerify(); });
        const ask = el('div', 'ae-vp-actions'); ask.append(confirm, cancel);
        row.append(el('div', 'ae-vp-run', `Se ejecutará: ${st.confirm}`), ask);
      } else actions.append(activate);
      return row;
    }
    async function vpSuggest(key, project) {
      const st = vpState(key);
      if (st.sugg || st.suggBusy) return;
      st.suggBusy = true;
      let list = [];
      try {
        list = arr(await call('verify_suggest', { project }))
          .map((x) => str(x && x.command).trim()).filter(Boolean).slice(0, 12);
      } catch (_) { list = []; }
      st.suggBusy = false; st.sugg = list;
      renderVerify();
    }
    async function vpSet(key, project, command, enabled, button) {
      const st = vpState(key);
      if (st.busy) return;
      st.busy = true; if (button) button.disabled = true;
      try {
        const saved = await call('verify_config_set', { project, command, enabled });
        const next = { project, command: str(saved && saved.command) || command, enabled: saved && typeof saved.enabled === 'boolean' ? saved.enabled : enabled,
          confirmedMs: Number(saved && saved.confirmedMs) || 0, updatedMs: Number(saved && saved.updatedMs) || 0 };
        vpConfig = [...vpConfig.filter((c) => vpKey(c.project) !== key), next];
        vpReq += 1; // a list asked before this change is older than it: when it arrives it must not overwrite it
        st.confirm = null; st.msg = '';
        u.vpStatus.textContent = next.enabled ? 'Verificación activada' : 'Verificación desactivada';
        refreshAudit();
      } catch (e) {
        st.confirm = null;
        const raw = typeof e === 'string' ? e : (e && typeof e.message === 'string' ? e.message : '');
        st.msg = (raw.replace(/\s+/g, ' ').trim() || 'No se pudo guardar el cambio').slice(0, 200);
        u.vpStatus.textContent = '';
      }
      st.busy = false;
      renderVerify();
    }
    async function loadVerify() {
      const my = ++vpReq;
      let list = [], failed = false;
      try {
        list = arr(await call('verify_config_list'))
          .filter((c) => c && typeof c === 'object' && str(c.project))
          .map((c) => ({ ...c, project: str(c.project), command: str(c.command), enabled: c.enabled === true }));
      } catch (_) { failed = true; }
      if (my !== vpReq) return;
      vpConfig = list; vpFailed = failed; vpLoaded = true;
      renderVerify();
    }

    // ---- memory: what is remembered, one project at a time, and the two different ways to forget -------
    // Nothing here reads the conversation: only the stored project summary and key are drawn, and only the
    // summary row of one project is deleted at a time.
    function renderMemProjects(failed) {
      if (!s.built) return;
      if (failed) { u.memList.replaceChildren(el('small', 'ae-hint', 'No se pudo leer la memoria de proyectos.')); return; }
      if (!memProjects.length) { u.memList.replaceChildren(el('small', 'ae-hint', MEM_EMPTY)); return; }
      u.memList.replaceChildren(...memProjects.map((p) => {
        const key = str(p.projectKey);
        const row = el('div', 'ae-audit-row ae-mem-row');
        row.dataset.project = key;
        const body = el('div', '');
        body.append(el('b', '', shortName(key)), el('div', 'ae-hint', str(p.summary)));
        const forget = el('button', 'btn ae-mem-forget', 'Olvidar'); forget.type = 'button';
        forget.addEventListener('click', () => onProjectForget(key, forget));
        row.append(body, forget);
        return row;
      }));
    }
    async function loadMemProjects() {
      const my = ++memLoad;
      let list = [], failed = false;
      try { list = arr(await call('memory_projects')).filter((p) => p && typeof p === 'object'); } catch (e) { failed = true; }
      if (my !== memLoad) return;
      memProjects = list;
      renderMemProjects(failed);
      renderVerify();
    }
    async function onProjectForget(key, button) {
      if (button) button.disabled = true;
      try {
        await call('memory_forget_project', { project: key });
        memProjects = memProjects.filter((p) => str(p.projectKey) !== key);
        renderMemProjects(false);
        renderVerify();
        u.memStatus.textContent = 'Olvidé ese proyecto.';
      } catch (e) {
        if (button) button.disabled = false;
        u.memStatus.textContent = 'No se pudo olvidar ese proyecto: ' + (str(e && e.message || e) || 'error');
      }
    }
    /** The AETHER view empties itself when Rust reports `cleared`; this only asks for it. */
    async function onConversationForget() {
      try {
        await call('aether_forget');
        u.memStatus.textContent = 'Olvidé la conversación.';
      } catch (e) {
        u.memStatus.textContent = 'No se pudo olvidar la conversación.';
      }
    }

    // ---- memory: one click to arm and one to confirm; it wipes the local database, never the live events -----
    function disarmMemory() { memArmed = false; memArm++; u.memClear.textContent = MEM_LABEL; }
    async function onMemoryClear() {
      if (!memArmed) {
        memArmed = true; u.memClear.textContent = 'Confirmar: borrar toda la memoria local';
        const mine = ++memArm;
        setTimeout(() => { if (memArmed && mine === memArm) disarmMemory(); }, 6000);
        return;
      }
      disarmMemory();
      try {
        await call('memory_clear');
        u.memStatus.textContent = 'Memoria local borrada.';
        loadMemProjects();
        loadLedger();
        if (deps.onMemoryCleared) deps.onMemoryCleared();
      } catch (e) { u.memStatus.textContent = 'No se pudo borrar la memoria local.'; }
    }

    return {
      get node() { if (!s.built) build(); return u.node; },
      /** Shows or hides the drawer; returns whether it is open. */
      toggle(on) {
        if (!s.built) build();
        const open = typeof on === 'boolean' ? on : u.node.hidden;
        u.node.hidden = !open;
        if (open) { loadAutonomy(); loadMemProjects(); u.vpStatus.textContent = ''; loadVerify(); renderNotes(); refreshAudit(); loadDsKey(); loadApiKeys(); loadEngine(); loadResidency(); loadNotify(); loadCoverage(); loadDigestCoverage(); loadLedger(); }
        return open;
      },
      refreshNotes: renderNotes,
      refreshAudit,
      isOpen: () => s.built && !u.node.hidden,
    };
  }

  return { create, AUTONOMY, AUDIT_ACTION, AUDIT_STATUS, balanceLine, engineName, hopNotice, engineLine };
});
