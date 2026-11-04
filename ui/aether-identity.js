// Scene labels are display data only; session/control identifiers stay unchanged.
(function(root,factory){const api=factory();if(typeof module==='object'&&module.exports)module.exports=api;else root.AetherIdentity=api;})(typeof window!=='undefined'?window:globalThis,function(){
  'use strict';
  function label(session) {
    const agent=String(session.agent||'Agente');
    const ref=String(session.sessionId||session.id||'').slice(-8);
    const origin=session.source==='gentle-shell'?'Pi / ':'';
    return `${origin}${agent}${ref?' #'+ref:''}${session.project?' · '+session.project:''}`;
  }
  return {label};
});
