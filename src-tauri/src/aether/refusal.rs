//! What stopped a call before it ran, in one word the model can act on. A permission that is missing, something out of
//! reach and a tool that does not exist are different things with different ways on. A call that did run and failed is
//! none of these: its result starts with «failed: ».

/// Goes at the start of the reason: `refuse(tool, &Because::State.says("…"))`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Because {
    /// The user has not allowed it: one plain question to them settles it.
    Permission,
    /// Out of reach from here: a host that does not answer, a folder outside the allowed ones, a login that is missing.
    Access,
    /// Too large or too many: it can be split, or waited for.
    Limit,
    /// The call is written wrong: another way of writing it works.
    Arguments,
    /// Something is in the way now: an agent in the folder, changes that were not saved.
    State,
    /// There is no tool for it: the general command may do.
    NoTool,
    /// Blocked to protect the user, whoever asks.
    Safety,
}

impl Because {
    const ALL: [Self; 7] = [Self::Permission, Self::Access, Self::Limit, Self::Arguments, Self::State, Self::NoTool, Self::Safety];

    fn tag(self) -> &'static str {
        match self {
            Self::Permission => "[permission] ", Self::Access => "[access] ", Self::Limit => "[limit] ",
            Self::Arguments => "[arguments] ", Self::State => "[state] ", Self::NoTool => "[no-tool] ", Self::Safety => "[safety] ",
        }
    }

    pub(crate) fn says(self, why: &str) -> String { format!("{}{why}", self.tag()) }
}

/// `why` with its kind: the one it already says, or `kind`.
pub(in crate::aether) fn of_kind(kind: Because, why: &str) -> String {
    if bare(why) == why { kind.says(why) } else { why.to_owned() }
}

/// `why` with its kind: the one it already says, or `kind`.
pub(in crate::aether) fn of_kind(kind: Because, why: &str) -> String {
    if bare(why) == why { kind.says(why) } else { why.to_owned() }
}

/// A reason as the user reads it: the word is only for the model.
pub(in crate::aether) fn bare(why: &str) -> &str {
    Because::ALL.iter().find_map(|kind| why.strip_prefix(kind.tag())).unwrap_or(why)
}

/// Why a call was refused, as the user reads it. `None` when it was not.
pub(in crate::aether) fn why(result: &str) -> Option<&str> { result.strip_prefix("refused: ").map(bare) }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_model_reads_what_kind_it_was_and_the_user_only_the_reason() {
        for kind in Because::ALL {
            let said = kind.says("hay un agente en esa carpeta");
            assert!(said.starts_with('[') && said.ends_with("hay un agente en esa carpeta"), "{said}");
            assert_eq!(bare(&said), "hay un agente en esa carpeta");
            assert_eq!(why(&format!("refused: {said}")), Some("hay un agente en esa carpeta"));
        }
        assert_eq!(why("refused: [otra cosa] sin clase"), Some("[otra cosa] sin clase"));
        assert_eq!(why("failed: salió con código 1"), None);
        assert_eq!(of_kind(Because::State, "vencido"), "[state] vencido");
        assert_eq!(of_kind(Because::State, &Because::Safety.says("no aquí")), "[safety] no aquí", "it keeps the kind it has");
    }
}
