use super::*;
use std::collections::HashMap;

pub(crate) struct Branch {
    pub conversation: Conversation,
    pub parent: Option<String>,
    pub message: Option<usize>,
    pub depth: usize,
}

impl Aether {
    pub(crate) fn fork_messages(&self) -> Result<Vec<AetherTurn>, String> {
        self.conversation_memory()?.fork_previews(&self.bound()?.current)
    }

    pub fn fork_conversation(&self, message_id: i64) -> Result<(Conversation, Vec<AetherTurn>), String> {
        self.open_branch(Some(message_id))
    }

    pub fn clone_conversation(&self) -> Result<(Conversation, Vec<AetherTurn>), String> {
        self.open_branch(None)
    }

    fn open_branch(&self, through: Option<i64>) -> Result<(Conversation, Vec<AetherTurn>), String> {
        let Ok(_turn) = self.turn.try_lock() else { return Err(BUSY.to_owned()) };
        if self.question_expires().is_some() { return Err(QUESTION.to_owned()); }
        let bound = self.bound()?;
        let key = Some(&bound.current);
        if !self.thread.turns(key).is_empty() || !self.thread.volatile_memory(key).is_empty() {
            return Err("hay mensajes privados en este chat; no se copiaron ni se cambió de conversación".into());
        }
        let memory = self.conversation_memory()?;
        if memory.purposes_excluded(&bound.current) {
            return Err("Esta conversación está excluida del contexto futuro. No creé una copia.".into());
        }
        let child = fresh_id(&memory, &bound.family);
        let now = crate::collector::now_ms();
        match through {
            Some(id) => memory.conversation_fork(&bound.current, id, &child, now),
            None => memory.conversation_clone(&bound.current, &child, now),
        }.map_err(|_| NOT_SAVED.to_owned())?;
        self.drop_pending();
        self.drop_backlog();
        self.set_current(&child);
        Ok((self.current_conversation()?, memory.conversation_turns(&child, SHOWN_TURNS)))
    }

    /// Produce parent-before-child rows. Only members of this bound family
    /// can be named or used for navigation, even in a malformed old database.
    pub(crate) fn related_conversations(&self, id: &str) -> Result<Vec<Branch>, String> {
        let memory = self.conversation_memory()?;
        let mut family: HashMap<_, _> = self.conversations()?.into_iter().map(|c| (c.id.clone(), c)).collect();
        if !family.contains_key(id) { return Err(format!("no existe ninguna conversación «{}»", clean(id, 40))); }
        let mut children = HashMap::<Option<String>, Vec<_>>::new();
        for mut link in memory.conversation_branches(id)? {
            if family.contains_key(&link.id) {
                link.parent_id = link.parent_id.filter(|p| family.contains_key(p));
                children.entry(link.parent_id.clone()).or_default().push(link);
            }
        }
        let mut stack: Vec<_> = children.remove(&None).unwrap_or_default()
            .into_iter().rev().map(|link| (link, 0)).collect();
        let mut output = Vec::new();
        while let Some((link, depth)) = stack.pop() {
            let Some(conversation) = family.remove(&link.id) else { continue };
            output.push(Branch { conversation, parent: link.parent_id, message: link.message, depth });
            if let Some(links) = children.remove(&Some(link.id)) {
                stack.extend(links.into_iter().rev().map(|child| (child, depth + 1)));
            }
        }
        if output.is_empty() { return Err("no se pudo leer la relación entre conversaciones".into()); }
        Ok(output)
    }
}
