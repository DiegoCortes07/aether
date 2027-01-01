//! A turn has two sides, and the first one it uses closes the other until it ends: what a page says moves no tool of this PC,
//! and what a file of this PC says goes out in no search. A request often needs both («búscalo en internet y arréglalo»). So
//! when the model calls something of the closed side, the request goes on there by itself in a turn of its own, without a
//! «sigue» in between. It may do there what their typed words allow, like after the news of any job (`waits.rs`).
//!
//! Once a page was read nothing goes out again until the user writes: that page could have asked for it.
use super::super::{is_explicit_web_turn, orders_work};
use crate::aether::{questionnaire, waits, Aether};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::aether) enum Side { Web, Here }

impl Side {
    /// What the turn that goes on there is told.
    pub(in crate::aether) fn opens(self) -> &'static str {
        match self {
            Self::Here => "Tu turno anterior leyó la web y por eso no pudo usar este PC. En este ya tienes sus herramientas, y no la web: haz lo que falta de la petición y compruébalo.",
            Self::Web => "Tu turno anterior leyó datos de este PC y por eso no pudo consultar la web. En este ya puedes: busca primero lo que falta, sin datos privados y antes de leer nada de este PC.",
        }
    }
}

impl Aether {
    /// The model called something of the `side` that this turn closed: what it reads back.
    pub(in crate::aether) fn closed_side(&self, side: Side) -> &'static str {
        let crosses = self.may_cross(side);
        if crosses { self.web.lock().unwrap().wanted = Some(side); }
        match (side, crosses) {
            (Side::Here, true) => "este turno leyó la web y ya no usa este PC. Termina con lo que encontraste y los datos que hacen falta para seguir, sin preguntar nada: al cerrar esta respuesta AETHER abre solo el turno que sigue, con las herramientas de este PC",
            (Side::Here, false) => "La consulta web cierra las acciones y lecturas locales de este turno. Responde solo con la evidencia recibida.",
            (Side::Web, true) => "este turno leyó datos de este PC y ya no consulta internet. Termina con lo que averiguaste y lo que hay que buscar, sin preguntar nada: al cerrar esta respuesta AETHER abre solo el turno que sigue, con la web",
            (Side::Web, false) => "no se puede consultar internet tras leer datos locales en este mismo turno. Si hace falta, di qué buscarías y pregúntalo en una frase: con su «sí», el turno que sigue puede",
        }
    }

    /// Whether the request of this turn may go on by itself on the other `side`. To look something up it has to say so.
    fn may_cross(&self, side: Side) -> bool {
        if !self.goes_on_alone() || !self.direct_chat() || self.read_only_host() { return false; }
        let here = self.conversation_key();
        let Some(words) = self.waits.order(here.as_ref()).filter(|_| self.waits.may_open(here.as_ref())) else { return false };
        side == Side::Here || self.web_block().is_none() && !self.waits.saw_web(here.as_ref()) && is_explicit_web_turn(&questionnaire::chosen(&words))
    }

    /// Whether the turn that runs leaves the rest of its request to the one that follows.
    pub(in crate::aether) fn crosses(&self) -> bool { self.web.lock().unwrap().wanted.is_some() }

    /// Whether the request also orders something here, which this turn cannot do after a page.
    pub(super) fn work_waits_here(&self) -> bool {
        self.may_cross(Side::Here) && self.waits.order(self.conversation_key().as_ref()).is_some_and(|words| orders_work(&questionnaire::chosen(&words)))
    }

    /// The turn ends with `reply`, and the next one begins where this one could not go. It only reads when their words order
    /// nothing there. A question left open waits for its answer.
    pub(in crate::aether) fn cross_over(&self, reply: &str) {
        let Some(side) = self.web.lock().unwrap().wanted.filter(|_| !waits::leaves_a_question(reply)) else { return };
        if !self.nothing_asked() { return; }
        self.waits.cross(self.conversation_key().as_ref(), side, side == Side::Web || self.work_waits_here(), reply);
    }
}
