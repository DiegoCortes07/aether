use super::*;

fn running(registry: &Registry, kind: Kind, label: &str) -> Arc<Running> {
    registry.register(kind, label.to_owned(), None).unwrap()
}

#[test]
fn stop_the_server_addresses_only_the_owned_server_not_a_build_or_an_os_pid() {
    let registry = Registry::default();
    let build = running(&registry, Kind::Build, "cargo build");
    let server = running(&registry, Kind::Server, "npm run dev");
    let list = registry.control("qué procesos están activos?").unwrap();
    assert!(list.contains("p1") && list.contains("p2") && list.contains("npm run dev"));
    for input in ["no mates el servidor", "dile que mate el servidor", "¿qué significa mata el servidor?",
                  "mata el servidor y cambia de rama", "si falla, mata el servidor", "mata el servidor de otro proyecto"] {
        assert!(registry.control(input).is_none(), "{input}");
    }
    assert!(registry.control("/kill 123").unwrap().contains("p"));
    assert!(!server.stopping() && !build.stopping());
    let reply = registry.control("Mata el servidor, por favor.").unwrap();
    assert!(reply.contains("p2"), "{reply}");
    assert!(server.stopping() && !build.stopping());
    drop(server);
    assert!(!registry.list().contains("p2"));
    assert!(registry.control("mata el servidor").unwrap().contains("No hay"));
    assert!(!build.stopping());
}

#[test]
fn ambiguous_server_stop_requires_an_exact_live_id_and_never_reuses_it() {
    let registry = Registry::default();
    let a = running(&registry, Kind::Server, "npm start");
    let b = running(&registry, Kind::Server, "cargo run");
    let reply = registry.control("mata el servidor").unwrap();
    assert!(reply.contains("/kill p1") && reply.contains("/kill p2"), "{reply}");
    assert!(!a.stopping() && !b.stopping());
    registry.control("/kill p2").unwrap();
    assert!(b.stopping() && !a.stopping());
    drop(b);
    let c = running(&registry, Kind::Server, "dotnet run");
    registry.control("mata el proceso p2").unwrap();
    assert!(!a.stopping() && !c.stopping());
    assert!(registry.list().contains("p3"));
    registry.shutdown();
    assert!(a.stopping() && c.stopping());
    assert!(registry.register(Kind::Build, "cargo build".into(), None).is_err());
}

#[test]
fn a_separate_chat_backend_cannot_stop_another_backends_work() {
    let first = Registry::default();
    let second = Registry::default();
    let task = running(&first, Kind::Git, "git pull --ff-only");
    assert!(second.control("/kill p1").unwrap().contains("No hay"));
    assert!(!task.stopping());
    assert!(first.control("/processes p1").unwrap().contains("git pull"));
    assert!(first.control("cancela el proceso p1").unwrap().contains("p1"));
    assert!(task.stopping());
}
