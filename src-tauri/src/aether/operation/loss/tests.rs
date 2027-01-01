use super::super::line::Shell;
use super::*;

/// What `command` would lose where the files `a.txt` and `src` exist, as `Kind target`.
fn lost(shell: Shell, command: &str) -> Vec<String> {
    of(&Line::written_for(command, shell), &|name| matches!(name, "a.txt" | "src")).iter().map(|l| format!("{:?} {}", l.what, l.target).trim().to_owned()).collect()
}

#[test]
fn what_cannot_be_undone_is_known_and_named() {
    for (command, expected) in [
        ("git push --force origin feature", vec!["Push feature"]), ("git push -f", vec!["Push"]), ("git push --force-with-lease=main origin main", vec!["Push main"]),
        ("git push origin +feature:main", vec!["Push main"]), ("git push origin --delete vieja", vec!["RemoteBranch vieja"]), ("git push origin :vieja", vec!["RemoteBranch vieja"]),
        ("git push --mirror", vec!["RemoteBranch"]), ("git reset --hard HEAD~2", vec!["Changes"]), ("git -C C:\\x reset --hard", vec!["Changes"]),
        ("git clean -fdx", vec!["Untracked"]), ("git branch -D vieja otra", vec!["Branch vieja", "Branch otra"]), ("git branch --delete --force vieja", vec!["Branch vieja"]),
        ("git checkout -- a.txt", vec!["Changes a.txt"]), ("git checkout .", vec!["Changes ."]), ("git checkout a.txt", vec!["Changes a.txt"]), ("git checkout -f main", vec!["Changes"]),
        ("git restore src", vec!["Changes src"]), ("git switch --discard-changes main", vec!["Changes"]), ("git stash drop", vec!["Stash"]), ("git stash clear", vec!["Stash"]),
        ("git worktree remove --force ../copia", vec!["Worktree ../copia"]), ("git rm -f a.txt", vec!["Changes a.txt"]),
        ("Remove-Item -Recurse -Force src", vec!["Folder src"]), ("Remove-Item src\\viejo -r", vec!["Folder src\\viejo"]), ("rmdir /s /q src", vec!["Folder src"]),
        ("del /s /q *.log", vec!["Folder *.log"]), ("rm -rf C:\\datos", vec!["Folder C:\\datos"]), ("Remove-Item *", vec!["Folder *"]),
        ("Get-ChildItem docs -Recurse | Remove-Item -Force", vec!["Folder docs"]), ("Remove-Item node_modules\\..\\src -Recurse", vec!["Folder node_modules\\..\\src"]),
        ("$carpeta = 'src'; Remove-Item $carpeta -Recurse", vec!["Folder $carpeta"]), ("npx rimraf src", vec!["Folder src"]), ("robocopy vacia src /MIR", vec!["Folder src"]), ("Get-ChildItem docs | ForEach-Object { Remove-Item $_.FullName -Recurse }", vec!["Folder docs"]),
        ("node -e \"fs.rmSync('src', { recursive: true })\"", vec!["Folder src"]), ("python -c \"import shutil; shutil.rmtree('datos')\"", vec!["Folder datos"]),
        ("psql -c 'DROP TABLE clientes'", vec!["Data clientes"]), ("redis-cli FLUSHALL", vec!["Data"]), ("sqlite3 app.db \"drop table if exists ventas\"", vec!["Data ventas"]),
        ("format D: /q", vec!["Disk D:"]), ("gh repo delete diego/prueba --yes", vec!["Elsewhere diego/prueba"]), ("gcloud compute instances delete maquina", vec!["Elsewhere maquina"]),
        ("terraform destroy -auto-approve", vec!["Elsewhere"]), ("docker volume rm datos", vec!["Elsewhere datos"]), ("cmd /c \"rd /s /q src\"", vec!["Folder src"]),
        ("git add .; git reset --hard; git clean -fd", vec!["Changes", "Untracked"]), ("ssh vm 'rm -rf /srv/app'", vec!["Folder /srv/app"]),
    ] { assert_eq!(lost(Shell::Power, command), expected, "{command}"); }
    for (command, expected) in [
        ("rm -rf src other", vec!["Folder src", "Folder other"]), ("sudo rm -r /srv/datos", vec!["Folder /srv/datos"]), ("find docs -name '*.md' -delete", vec!["Folder docs"]),
        ("find src -type f | xargs rm", vec!["Folder src"]), ("rsync -a --delete a/ b/", vec!["Folder b/"]), ("dd if=x.iso of=/dev/sda", vec!["Disk /dev/sda"]),
        ("mkfs.ext4 /dev/sdb1", vec!["Disk /dev/sdb1"]), ("echo 'DROP DATABASE app;' | mysql", vec!["Data app"]),
    ] { assert_eq!(lost(Shell::Posix, command), expected, "{command}"); }
}

#[test]
fn what_is_made_again_or_kept_somewhere_is_not_a_loss() {
    for command in [
        "Remove-Item -Recurse -Force node_modules", "Remove-Item node_modules, dist, target -Recurse -Force", "rm -r src\\app\\.next", "rmdir /s /q build", "Remove-Item __pycache__ -Recurse",
        "Remove-Item coverage\\* -Recurse", "Remove-Item $env:TEMP\\prueba -Recurse", "Remove-Item a.txt", "Remove-Item a.txt -Force", "git push origin feature", "git push --force --dry-run",
        "git push -u origin feature", "git branch -d fusionada", "git checkout main", "git checkout -b nueva", "git restore --staged a.txt", "git clean -nd", "git reset --soft HEAD~1", "git reset",
        "git stash", "git stash pop", "git worktree remove ../copia", "git commit -m 'git reset --hard; rm -rf src'", "echo 'drop table x'", "Format-Table", "git rm --cached a.txt", "git log --grep 'push --force'",
        "Get-ChildItem -Recurse -Filter node_modules | Remove-Item -Recurse -Force", "docker rm web", "npm run format", "git switch main", "cargo clean",
        "Get-ChildItem -Recurse -Directory -Filter node_modules | % { Remove-Item $_.FullName -Recurse -Force }",
    ] { assert_eq!(lost(Shell::Power, command), Vec::<String>::new(), "{command}"); }
    assert_eq!(lost(Shell::Posix, "rm -rf /tmp/prueba node_modules"), Vec::<String>::new());
    assert_eq!(lost(Shell::Posix, "rm -rf /tmp/../etc"), ["Folder /tmp/../etc"]);
}

fn all_asked(order: &str, command: &str) -> bool {
    let losses = of(&Line::written_for(command, Shell::Power), &|_| false);
    assert!(!losses.is_empty(), "{command}");
    losses.iter().all(|loss| loss.asked(order))
}

#[test]
fn the_words_of_the_order_ask_for_a_loss_when_they_name_it() {
    for (order, command) in [
        ("borra la rama vieja", "git branch -D vieja"), ("elimina la rama feature/pagos que ya esta fusionada", "git branch -D feature/pagos"),
        ("bro borra las ramas viejas", "git branch -D una otra"), ("descarta los cambios de ese repo", "git reset --hard"), ("deshaz todo lo que hiciste", "git reset --hard"),
        ("vuelve a como estaba antes", "git checkout -- ."), ("haz un push forzado a main", "git push --force origin main"), ("sube la rama con --force", "git push --force"),
        ("sube la rama, fuerza si hace falta", "git push -f origin x"), ("borra la carpeta docs/viejo", "Remove-Item docs\\viejo -Recurse"), ("limpia la carpeta descargas", "Remove-Item descargas -Recurse"),
        ("puedes borrar la carpeta prueba?", "Remove-Item prueba -Recurse -Force"), ("haz un git reset --hard", "git reset --hard"), ("corre git clean -fdx y luego compila", "git clean -fdx"),
        ("borra la tabla clientes", "psql -c 'drop table clientes'"), ("delete the old-docs folder", "Remove-Item old-docs -Recurse"), ("elimina esa carpeta", "Remove-Item x -Recurse"),
        ("compila y borra la carpeta salida", "Remove-Item salida -Recurse"), ("la carpeta «mis cosas» ya no sirve, bórrala", "Remove-Item 'mis cosas' -Recurse"), ("borra el stash", "git stash clear"),
        ("borra la rama vieja del remoto", "git push origin --delete vieja"), ("borra todo lo de la carpeta tmp-pruebas", "Remove-Item tmp-pruebas\\* -Recurse"), ("apaga y borra la maquina prueba-1", "gcloud compute instances delete prueba-1"),
        ("arregla el build. No toques la bd. Borra la carpeta salida", "Remove-Item salida -Recurse"), ("formatea el disco D:", "format D: /q"), ("quita las copias de trabajo viejas", "git worktree remove --force ../x"),
        ("borra todo menos la carpeta src", "Remove-Item docs -Recurse"), ("elimina docs y src", "Remove-Item src -Recurse"), ("borra las carpetas a1, b2 y c3", "Remove-Item c3 -Recurse"),
        ("corre `git reset --hard HEAD~1`", "git reset --hard HEAD~1"), ("quiero que borres la carpeta docs", "Remove-Item docs -Recurse"), ("vuelve a la version anterior", "git reset --hard HEAD~1"),
        ("bórrala", "git branch -D vieja"), ("borra todo eso", "Remove-Item salida -Recurse"), ("borra las 3 ramas de prueba", "git branch -D prueba-1"), ("limpia las ramas viejas", "git branch -D una"),
        ("borra el contenido de docs", "Remove-Item docs\\* -Recurse"), ("resetea la base de datos", "psql -c 'drop database app'"), ("restaura el archivo a.txt", "git checkout -- a.txt"),
        ("borra la rama de pagos", "git branch -D feature/pagos-v2"), ("pisa lo que haya en main", "git push --force origin main"),
    ] { assert!(all_asked(order, command), "«{order}» asks for {command}"); }
}

#[test]
fn a_loss_that_the_order_does_not_name_is_not_asked_for() {
    for (order, command) in [
        ("arregla el error de compilación", "git reset --hard"), ("sube los cambios", "git push --force"), ("limpia el código", "Remove-Item src -Recurse"), ("no borres la carpeta docs", "Remove-Item docs -Recurse"),
        ("borra la rama pagos", "git branch -D cobros"), ("borra la rama vieja", "Remove-Item src -Recurse"), ("borra la carpeta docs", "Remove-Item src -Recurse"), ("borra todo menos la carpeta src", "Remove-Item src -Recurse"),
        ("sube esto sin forzar", "git push --force"), ("qué pasa si borro la carpeta docs?", "Remove-Item docs -Recurse"), ("escribe un borrador de la carpeta docs", "Remove-Item docs -Recurse"),
        ("arregla el botón que borra la tabla clientes, no toques los datos", "git reset --hard"), ("", "git clean -fd"), ("actualiza la rama principal", "git reset --hard"),
        ("borra el archivo a.txt", "Remove-Item src -Recurse"), ("nunca uses push --force", "git push --force"), ("borra la carpeta docs, sin tocar src", "Remove-Item src -Recurse"), ("compila y prueba", "terraform destroy"),
        ("arregla el botón que borra la carpeta docs", "Remove-Item docs -Recurse"), ("elimina ese botón", "Remove-Item src -Recurse"), ("quita todos los errores de compilación", "git reset --hard"),
        ("limpia el proyecto", "Remove-Item src -Recurse"), ("borra el archivo viejo de la carpeta src", "Remove-Item src -Recurse"), ("vuelve a intentarlo", "git reset --hard"), ("vuelve a compilar todo", "git reset --hard"),
        ("arregla el dropdown de la tabla", "psql -c 'drop table clientes'"), ("la carpeta docs fue eliminada por error, recupérala", "Remove-Item docs -Recurse"), ("borra todo", "format D: /q"),
        ("agrega un botón para borrar la carpeta docs", "Remove-Item docs -Recurse"), ("descarta los cambios de a.txt", "git reset --hard"), ("fuerza el push de la rama pagos", "git push --force origin main"),
        ("fuerza el build", "git push --force"), ("arregla la eliminación de carpetas", "Remove-Item src -Recurse"), ("la rama pagos no sirve, bórrala", "git branch -D cobros"),
    ] { assert!(!all_asked(order, command), "«{order}» does not ask for {command}"); }
}

#[test]
fn a_plain_yes_settles_what_was_asked_and_nothing_else_does() {
    let docs = Loss::new(What::Folder, "docs");
    for answer in [
        "si", "sí", "Sí.", "dale", "dale bro", "ok hazlo", "ok", "sí, bórrala", "si borralo", "bórrala", "borra eso", "sigue", "si, borra docs", "si borra la carpeta docs", "sí por favor",
        "si bro dale", "yes, delete it", "hazlo ya", "claro", "Sí, borra todo eso", "sí, las dos", "si porfa", "ok y luego compila", "sí, bórrala y sigue con lo demás", "dale, y cuéntame cómo quedó",
    ] { assert!(docs.agreed(answer), "{answer}"); }
    for answer in [
        "no", "mejor no", "sí, pero no toques docs", "si puedes", "si quieres", "ok, usa otra carpeta", "¿sí?", "sí, borra src", "vale, mejor muévela", "espera", "si borras la carpeta avísame", "",
        "si no hay nada importante", "no, sigue con lo demás", "borrado", "qué carpeta?", "sí, y solo si está vacía", "ok y mejor muévela", "sí y no toques src", "ok, compila",
    ] { assert!(!docs.agreed(answer), "{answer}"); }
}

#[test]
fn a_yes_is_about_what_the_question_says_that_goes() {
    let (docs, changes) = (Loss::new(What::Folder, r"C:\repo\docs"), Loss::new(What::Changes, ""));
    for text in [
        "Encontré esto. ¿Borro «docs» con todo su contenido? No se puede deshacer.", "¿Elimino la carpeta docs?", "Hay que borrar docs. No se puede deshacer. ¿Lo hago?", "Borro la carpeta docs",
        r"¿Borro «C:\repo\docs» y «src»?",
    ] { assert!(docs.named_in(text), "{text}"); }
    for text in [
        "¿Borro «src» con todo su contenido?", "¿Compilo docs?", "Borré docs ayer.\nAhora falta lo demás.\nTambién hay cambios.\nY pruebas.\n¿Sigo con la compilación?", "Uso Postgres", "",
    ] { assert!(!docs.named_in(text), "{text}"); }
    assert!(changes.named_in("¿Descarto los cambios de la carpeta que no están en un commit? No se puede deshacer."));
    assert!(!changes.named_in("¿Compilo? No se puede deshacer."), "the warning is not the question");
}

#[test]
fn a_yes_lasts_as_long_as_its_order_and_covers_only_what_was_asked() {
    let (docs, src) = (Loss::new(What::Folder, "docs"), Loss::new(What::Folder, "src"));
    let mut asked = Asked::default();
    let open = |asked: &mut Asked, order: &str, loss: &Loss| !asked.open(1, order, vec![loss.clone()]).is_empty();
    let say = |asked: &mut Asked, said: &str| asked.answered(said, |loss| loss.agreed(said));
    assert!(open(&mut asked, "limpia el proyecto", &docs) && open(&mut asked, "limpia el proyecto", &docs), "trying again in the same turn is no yes");
    say(&mut asked, "sí");
    assert!(!open(&mut asked, "sí", &docs), "the turn of the yes");
    assert!(!open(&mut asked, "limpia  el\nproyecto", &docs), "its order, when the host goes on with it");
    assert!(!open(&mut asked, "limpia el proyecto y compila", &docs), "the order only grew");
    assert!(open(&mut asked, "limpia el proyecto", &src), "nobody asked about that one");
    // They wrote something else: what was asked is not asked any more, and a later yes is for another thing.
    say(&mut asked, "qué hay en src");
    assert!(!open(&mut asked, "limpia el proyecto", &docs), "a job of that order that ends now goes on with it");
    say(&mut asked, "sí");
    assert!(open(&mut asked, "sí", &src) && open(&mut asked, "sí", &docs));
}

#[test]
fn another_order_another_chat_and_the_same_words_again_begin_from_nothing() {
    let docs = Loss::new(What::Folder, "docs");
    let settled = || {
        let mut asked = Asked::default();
        assert_eq!(asked.open(1, "limpia el proyecto", vec![docs.clone()]).len(), 1);
        asked.answered("dale", |loss| loss.agreed("dale"));
        asked
    };
    assert!(settled().open(1, "limpia el proyecto", vec![docs.clone()]).is_empty());
    assert_eq!(settled().open(1, "sube los cambios", vec![docs.clone()]).len(), 1);
    assert_eq!(settled().open(2, "limpia el proyecto", vec![docs.clone()]).len(), 1);
    for next in ["limpia el proyecto", "limpia el proyecto y sube los cambios"] {
        let mut asked = settled();
        asked.answered(next, |loss| loss.agreed(next));
        assert_eq!(asked.open(1, next, vec![docs.clone()]).len(), 1, "{next}");
    }
}

#[test]
fn the_question_names_what_goes_and_that_it_does_not_come_back() {
    let of = |command: &str| of(&Line::written_for(command, Shell::Power), &|_| false);
    for (command, question) in [
        ("git push --force origin main", "¿Sobrescribo en el remoto la rama «main»? No se puede deshacer."),
        ("git branch -D vieja", "¿Borro la rama «vieja» con el trabajo que no esté fusionado? No se puede deshacer."),
        ("Remove-Item docs -Recurse", "¿Borro «docs» con todo su contenido? No se puede deshacer."),
        ("Remove-Item a, b, c -Recurse", "¿Borro «a», «b» y «c» con todo su contenido? No se puede deshacer."),
        ("git reset --hard; git clean -fd", "¿Descarto los cambios de la carpeta que no están en un commit? ¿Borro los archivos que Git no tiene registrados? No se puede deshacer."),
    ] { assert_eq!(questions(&of(command)), question, "{command}"); }
    // Whatever it asks, a plain yes to that settles each of them.
    let long = format!("C:\\{}\\docs", "carpeta\\".repeat(20));
    for command in [
        "git push --force origin main", "git push -f", "git push origin --delete vieja", "git reset --hard", "git checkout -- a.txt", "git clean -fdx", "git branch -D una otra", "git stash clear",
        "git worktree remove --force ../copia", "Remove-Item docs, src\\viejo -Recurse", "psql -c 'drop table clientes'", "redis-cli flushall", "format D: /q", "gh repo delete diego/prueba", "terraform destroy",
        &format!("Remove-Item {long} -Recurse"),
    ] {
        let losses = of(command);
        let question = questions(&losses);
        assert!(!losses.is_empty() && losses.iter().all(|loss| loss.named_in(&question) && loss.agreed("sí")), "{command}: {question}");
    }
}

#[test]
fn what_goes_by_a_variable_cannot_be_asked_about() {
    let hidden = |command: &str| of(&Line::written_for(command, Shell::Power), &|_| false).iter().any(Loss::hidden);
    for command in ["$carpeta = 'src'; Remove-Item $carpeta -Recurse", "$todo | ForEach-Object { Remove-Item $_ -Recurse }", "git branch | % { git branch -D $_ }"] { assert!(hidden(command), "{command}"); }
    for command in ["Remove-Item src -Recurse", "Remove-Item $HOME\\docs -Recurse", "Remove-Item \"$env:USERPROFILE\\docs\" -Recurse", "terraform destroy"] { assert!(!hidden(command), "{command}"); }
}
