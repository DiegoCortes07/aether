use super::*;

#[test]
fn cli_catalogs_are_program_scoped_and_exclude_implicit_defaults() {
    for (program, engine) in [("claude", "claude"), ("codex", "openai"), ("agy", "agy")] {
        let actual = for_program(program).unwrap();
        let expected: Vec<_> = models::names(engine).into_iter().filter(|m| *m != "default").collect();
        assert_eq!(actual.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), expected);
        for c in actual { assert_eq!(c.efforts.unwrap(), models::efforts_for(engine, &c.id)); }
    }
}

#[test]
fn unsupported_catalogs_are_unavailable_not_an_empty_verified_list() {
    for program in ["gentle-shell", "opencode", "deepseek"] { assert!(for_program(program).is_none()); }
}
