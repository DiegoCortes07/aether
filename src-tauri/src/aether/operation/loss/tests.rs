use super::super::line::Shell;
use super::*;

/// What `command` would lose where `a.txt`, `src` and `../otro/b.txt` exist, each folder a project of its name.
fn there(shell: Shell, command: &str) -> Vec<Loss> {
    let exists = |path: &Path| ["a.txt", "src", "../otro/b.txt"].iter().any(|known| Path::new(known) == path);
    of(&Line::written_for(command, shell), &exists, &|at| at.to_string_lossy().into_owned())
}

/// The same, as `Kind target`.
fn lost(shell: Shell, command: &str) -> Vec<String> {
    there(shell, command).iter().map(|l| format!("{:?} {}", l.what, l.target).trim().to_owned()).collect()
}

#[test]
fn what_cannot_be_undone_is_known_and_named() {
    for (command, expected) in [
        ("git push --force origin feature", vec!["Push feature"]), ("git push -f", vec!["Push"]), ("git push --force-with-lease=main origin main", vec!["Push main"]),
        ("git push origin +feature:main", vec!["Push main"]), ("git push origin --delete vieja", vec!["RemoteBranch vieja"]), ("git push origin :vieja", vec!["RemoteBranch vieja"]),
        ("git push --mirror", vec!["RemoteBranch"]), ("git reset --hard HEAD~2", vec!["Changes"]), ("git -C C:\\x reset --hard", vec!["Changes"]), ("wsl bash -c 'rm -rf src'", vec!["Folder src"]), ("wsl -d Ubuntu -- sh -c \"cd x && rm -rf 'un sitio'\"", vec!["Folder un sitio"]), ("wsl rm -rf src", vec!["Folder src"]),
        ("cmd /c bash -c \"rm -rf src\"", vec!["Folder src"]), ("cmd /c \"C:\\Program Files\\Git\\bin\\git.exe\" reset --hard", vec!["Changes"]), ("cmd /c rd /s /q \"un sitio\"", vec!["Folder un sitio"]),
        ("git clean -fdx", vec!["Untracked"]), ("git branch -D vieja otra", vec!["Branch vieja", "Branch otra"]), ("git branch --delete --force vieja", vec!["Branch vieja"]),
        ("git checkout -- a.txt", vec!["Changes a.txt"]), ("git checkout .", vec!["Changes ."]), ("git checkout a.txt", vec!["Changes a.txt"]), ("git checkout -f main", vec!["Changes"]),
        ("git restore src", vec!["Changes src"]), ("git switch --discard-changes main", vec!["Changes"]), ("git stash drop", vec!["Stash"]), ("git stash clear", vec!["Stash"]),
        ("git worktree remove --force ../copia", vec!["Worktree ../copia"]), ("git rm -f a.txt", vec!["Changes a.txt"]),
        ("Remove-Item -Recurse -Force src", vec!["Folder src"]), ("Remove-Item src\\viejo -r", vec!["Folder src\\viejo"]), ("rmdir /s /q src", vec!["Folder src"]),
        ("del /s /q *.log", vec!["Folder *.log"]), ("rm -rf C:\\datos", vec!["Folder C:\\datos"]), ("Remove-Item *", vec!["Folder *"]),
        ("Get-ChildItem docs -Recurse | Remove-Item -Force", vec!["Folder docs"]), ("Remove-Item node_modules\\..\\src -Recurse", vec!["Folder node_modules\\..\\src"]),
        ("$carpeta = 'src'; Remove-Item $carpeta -Recurse", vec!["Folder src"]), ("npx rimraf src", vec!["Folder src"]), ("robocopy vacia src /MIR", vec!["Folder src"]), ("Get-ChildItem docs | ForEach-Object { Remove-Item $_.FullName -Recurse }", vec!["Folder docs"]),
        ("node -e \"fs.rmSync('src', { recursive: true })\"", vec!["Folder src"]), ("python -c \"import shutil; shutil.rmtree('datos')\"", vec!["Folder datos"]),
        ("psql -c 'DROP TABLE clientes'", vec!["Data clientes"]), ("redis-cli FLUSHALL", vec!["Data"]), ("sqlite3 app.db \"drop table if exists ventas\"", vec!["Data ventas"]),
        ("format D: /q", vec!["Disk D:"]), ("gh repo delete diego/prueba --yes", vec!["Elsewhere diego/prueba"]), ("gcloud compute instances delete maquina", vec!["Elsewhere maquina"]),
        ("terraform destroy -auto-approve", vec!["Elsewhere"]), ("docker volume rm datos", vec!["Elsewhere datos"]), ("cmd /c \"rd /s /q src\"", vec!["Folder src"]),
        ("git add .; git reset --hard; git clean -fd", vec!["Changes", "Untracked"]), ("ssh vm 'rm -rf /srv/app'", vec!["Folder /srv/app"]),
        // By a method, by a variable, by a program that runs another one or with its version.
        ("(Get-Item src).Delete($true)", vec!["Folder src"]), ("Get-ChildItem src -Directory | % { $_.Delete($true) }", vec!["Folder src"]), ("Get-ChildItem src -Directory | % Delete $true", vec!["Folder src"]),
        ("Get-ChildItem src -Directory | foreach -MemberName Delete -ArgumentList $true", vec!["Folder src"]), ("foreach ($f in Get-ChildItem src -Recurse) { Remove-Item $f.FullName }", vec!["Folder src"]),
        ("$todo = Get-ChildItem src -Recurse; $todo | Remove-Item", vec!["Folder src"]), ("Get-ChildItem src -Recurse\n| Remove-Item", vec!["Folder src"]), ("Remove-Item src -Recurse:$true", vec!["Folder src"]),
        ("npx -y rimraf@5 src", vec!["Folder src"]), ("npx del-cli src", vec!["Folder src"]), ("npx shx rm -rf src", vec!["Folder src"]), ("node -e \"fs.promises.rm('src', { recursive: true })\"", vec!["Folder src"]),
        ("python -c \"import os; os.system('rm -rf src')\"", vec!["Folder src"]), ("node -e \"require('child_process').execSync('git reset --hard', { stdio: 'inherit' })\"", vec!["Changes"]),
        ("python -c \"import subprocess; subprocess.run(['git', 'branch', '-D', 'vieja'])\"", vec!["Branch vieja"]),
        // The data of a project, and what a service keeps, by the other commands that empty them.
        ("docker compose down -v", vec!["Data docker compose"]), ("docker-compose down --volumes", vec!["Data docker compose"]), ("psql -c \"DELETE FROM usuarios\"", vec!["Data usuarios"]), ("sqlite3 app.db 'delete from ventas;'", vec!["Data ventas"]),
        ("mongosh app --eval 'db.usuarios.drop()'", vec!["Data usuarios"]), ("supabase db reset", vec!["Data supabase"]), ("npx prisma migrate reset --force", vec!["Data prisma"]), ("npx prisma db push --force-reset", vec!["Data prisma"]), ("php artisan migrate:fresh", vec!["Data artisan"]),
        ("psql -c \"DELETE FROM a WHERE id = 3; DELETE FROM b\"", vec!["Data b"]), ("psql -c \"DROP   TABLE\n  clientes, pagos; TRUNCATE ventas\"", vec!["Data clientes", "Data pagos", "Data ventas"]), ("python manage.py flush --no-input", vec!["Data manage.py"]), ("npx sequelize-cli db:drop", vec!["Data sequelize-cli"]), ("gh codespace delete -c prueba", vec!["Elsewhere prueba"]),
        ("gh api -XDELETE repos/diego/prueba", vec!["Elsewhere repos/diego/prueba"]), ("rails db:drop", vec!["Data rails"]), ("gh release delete v1 --yes", vec!["Elsewhere v1"]), ("gh api -X DELETE repos/diego/prueba", vec!["Elsewhere repos/diego/prueba"]), ("gh api --method=DELETE /repos/diego/prueba", vec!["Elsewhere /repos/diego/prueba"]),
        ("gsutil -m rm -r gs://cubo/datos", vec!["Elsewhere gs://cubo/datos"]), ("gcloud storage rm --recursive gs://cubo", vec!["Elsewhere gs://cubo"]), ("Clear-RecycleBin -Force", vec!["Folder papelera"]), ("wsl --unregister Ubuntu", vec!["Disk Ubuntu"]),
        ("git restore --source HEAD~1 a.txt", vec!["Changes a.txt"]), ("git restore -s main src", vec!["Changes src"]), ("Get-ChildItem docs | Remove-Item -Force", vec!["Folder docs"]), ("Get-ChildItem -Force | Remove-Item -Force", vec!["Folder ."]),
    ] { assert_eq!(lost(Shell::Power, command), expected, "{command}"); }
    for (command, expected) in [
        ("rm -rf src other", vec!["Folder src", "Folder other"]), ("sudo rm -r /srv/datos", vec!["Folder /srv/datos"]), ("find docs -name '*.md' -delete", vec!["Folder docs"]),
        ("find src -type f | xargs rm", vec!["Folder src"]), ("rsync -a --delete a/ b/", vec!["Folder b/"]), ("dd if=x.iso of=/dev/sda", vec!["Disk /dev/sda"]),
        ("mkfs.ext4 /dev/sdb1", vec!["Disk /dev/sdb1"]), ("echo 'DROP DATABASE app;' | mysql", vec!["Data app"]),
    ] { assert_eq!(lost(Shell::Posix, command), expected, "{command}"); }
}

/// What a variable holds is known when the same line says it, all of it.
#[test]
fn a_folder_that_goes_by_a_variable_is_named_by_what_the_line_gave_it() {
    for (command, expected) in [
        ("$d = 'docs'; Remove-Item -Recurse $d", vec!["Folder docs"]), ("$d = 'dist'; $d = 'docs'; Remove-Item -Recurse $d", vec!["Folder docs"]), ("foreach ($d in 'dist','docs') { Remove-Item -Recurse $d }", vec!["Folder docs"]),
        ("'dist','docs' | % { Remove-Item -Recurse $_ }", vec!["Folder docs"]), ("$r = 'docs'; Remove-Item -Recurse \"$r\\viejo\"", vec!["Folder docs\\viejo"]), ("$t = Join-Path 'docs' 'viejo'; Remove-Item -Recurse $t", vec!["Folder docs/viejo"]),
        ("cd $env:TEMP; Remove-Item -Recurse ..\\docs", vec!["Folder ..\\docs"]), ("cd dist; Remove-Item -Recurse C:\\docs", vec!["Folder C:\\docs"]), ("$t = \"$env:TEMP\\..\\docs\"; Remove-Item -Recurse $t", vec!["Folder $env:TEMP\\..\\docs"]),
        // Nobody can read these.
        ("$d = Read-Host; Remove-Item -Recurse $d", vec!["Folder $d"]), ("$d = 'do' + 'cs'; Remove-Item -Recurse $d", vec!["Folder $d"]), ("$d = 'dist'; $d = Get-Location; Remove-Item -Recurse $d", vec!["Folder $d"]), ("$t = Join-Path (Get-Location) 'x'; Remove-Item -Recurse $t", vec!["Folder $t"]),
        ("$d = 'dist'; $d += 's'; Remove-Item -Recurse $d", vec!["Folder $d"]), ("$d = 'dist', (Get-Content lista.txt); Remove-Item -Recurse $d", vec!["Folder $d"]), ("$d = if ($x) { 'docs' } else { 'dist' }; Remove-Item -Recurse $d", vec!["Folder $d"]),
        ("$d = 'dist'; function Limpia($d) { Remove-Item -Recurse $d }; Limpia 'docs'", vec!["Folder $d"]), ("$d = 'dist'; Remove-Item -Recurse $d.Parent", vec!["Folder $d.Parent"]), ("cd C:\\dev\\build\\web; Remove-Item -Recurse src", vec!["Folder src"]),
        ("cd $env:TEMP; Clear-RecycleBin -Force", vec!["Folder papelera"]), ("$d = 'dist'; $script:d = 'docs'; Remove-Item -Recurse $d", vec!["Folder docs"]),
        ("(Get-Content lista.txt), 'dist' | % { Remove-Item -Recurse $_ }", vec!["Folder"]), ("Remove-Item (Get-Item docs).FullName -Recurse", vec!["Folder docs"]), ("foreach ($b in 'una', 'otra') { git branch -D $b }", vec!["Branch una", "Branch otra"]),
    ] { assert_eq!(lost(Shell::Power, command), expected, "{command}"); }
    for (command, expected) in [
        ("D=docs; rm -rf \"$D\"", vec!["Folder docs"]), ("for d in dist docs; do rm -rf \"$d\"; done", vec!["Folder docs"]), ("D=dist; D=$(pwd); rm -rf $D", vec!["Folder $D"]), ("d=dist; ls | while read d; do rm -rf \"$d\"; done", vec!["Folder $d"]),
        ("T=$(mktemp -d docs/XXXX); rm -rf $T", vec!["Folder $T"]), ("D=dist cargo check; rm -rf $D", vec!["Folder $D"]), ("trap 'rm -rf docs' EXIT", vec!["Folder docs"]), ("for d in $(ls -d viejo/*/); do rm -rf \"$d\"; done", vec!["Folder viejo/*/"]),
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
        "docker compose down", "psql -c \"DELETE FROM usuarios WHERE id = 3\"", "psql -c \"DELETE FROM usuarios\n  WHERE id = 3\"", "psql -c \"DELETE FROM a WHERE id = 3; SELECT * FROM b\"", "python manage.py migrate", "gh api repos/x/y", "gh api -X PATCH repos/x/y -f name=delete", "gh run delete 3", "gh cache delete --all", "gh secret list", "npx prisma migrate dev", "supabase db push", "gsutil rm gs://cubo/a.txt", "wsl -l -v", "wsl -d Ubuntu ls",
        "Get-ChildItem docs\\*.tmp | Remove-Item", "Get-ChildItem docs | Where-Object { $_.Length -eq 0 } | Remove-Item", "Get-ChildItem a.txt | Remove-Item", "Get-ChildItem -Filter *.log | Remove-Item", "Get-ChildItem dist | Remove-Item",
        "Get-ChildItem *.log | % { $_.Delete() }", "(Get-Item a.txt).Delete()", "foreach ($f in Get-ChildItem *.log) { Remove-Item $f }", "Remove-Item src -Recurse -WhatIf", "node -e \"fs.rmSync('a.txt')\"", "node -e \"console.log('rm -rf src')\"",
    ] { assert_eq!(lost(Shell::Power, command), Vec::<String>::new(), "{command}"); }
    assert_eq!(lost(Shell::Posix, "rm -rf /tmp/prueba node_modules"), Vec::<String>::new());
    // Nor is it one when the line itself says what its variable holds, or where it works.
    for command in [
        "Remove-Item (Join-Path $env:TEMP 'prueba') -Recurse -Force", "$t = $env:TEMP + '\\prueba'; Remove-Item -Recurse $t", "$t = New-Item -ItemType Directory (Join-Path $env:TEMP 'x'); Remove-Item $t.FullName -Recurse", "$t = \"$env:TEMP\\x-$(Get-Random)\"; Remove-Item $t -Recurse",
        "'dist', 'build' | Where-Object { Test-Path $_ } | % { Remove-Item $_ -Recurse }", "$t = \"$env:TEMP\\prueba\"; New-Item -ItemType Directory $t; Remove-Item $t -Recurse -Force", "$t = Join-Path $env:TEMP 'prueba'; Remove-Item -Recurse \"$t\\a\"", "$t = Join-Path $env:TEMP (\"x-\" + [guid]::NewGuid()); Remove-Item $t -Recurse",
        "$t = Join-Path ([IO.Path]::GetTempPath()) 'x'; Remove-Item -Recurse $t", "$t = New-Item -ItemType Directory -Path \"$env:TEMP\\x\"; Remove-Item -Recurse $t", "$a = $env:TEMP; $t = \"$a\\x\"; rm -r $t",
        "foreach ($d in 'node_modules','dist') { Remove-Item -Recurse -Force $d }", "'node_modules', 'dist' | % { Remove-Item -Recurse -Force $_ }", "$todo = @('dist', 'build'); $todo | Remove-Item -Recurse", "cd $env:TEMP; Remove-Item -Recurse prueba", "cd dist; Remove-Item -Recurse assets",
    ] { assert_eq!(lost(Shell::Power, command), Vec::<String>::new(), "{command}"); }
    for command in [
        "tmp=$(mktemp -d); cp a.txt \"$tmp\"; rm -rf \"$tmp\"", "T=\"$(mktemp -d)\" && ls \"$T\" && rm -rf \"$T\"", "T=/tmp/prueba; mkdir -p $T; rm -rf ${T}/a", "export T=/tmp/prueba; rm -rf $T", "for d in node_modules dist; do rm -rf \"$d\"; done", "cd /tmp && rm -rf prueba",
        "tmp=$(mktemp -d) && trap 'rm -rf \"$tmp\"' EXIT", "rm -rf \"${TMPDIR:-/tmp}/prueba\"",
    ] { assert_eq!(lost(Shell::Posix, command), Vec::<String>::new(), "{command}"); }
    assert_eq!(lost(Shell::Posix, "rm -rf /tmp/../etc"), ["Folder /tmp/../etc"]);
}

fn all_asked(order: &str, command: &str) -> bool {
    let losses = there(Shell::Power, command);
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
        ("borra los volumenes de docker", "docker compose down -v"), ("haz docker compose down -v", "docker compose down -v"), ("resetea la base de datos", "supabase db reset"), ("corre supabase db reset", "supabase db reset"), ("vacia la tabla usuarios", "psql -c 'delete from usuarios'"),
        ("borra el release v1", "gh release delete v1"), ("vacia la papelera", "Clear-RecycleBin"), ("borra la distro ubuntu", "wsl --unregister Ubuntu"), ("borra lo que hay en el bucket cubo", "gsutil rm -r gs://cubo"),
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
fn a_question_a_report_or_a_complaint_about_a_loss_does_not_ask_for_it() {
    let (docs, old, reset) = ("Remove-Item docs -Recurse", "git branch -D vieja", "git reset --hard");
    for (order, command) in [
        // Questions, written in a hurry and without their signs.
        ("explicame que hace git reset --hard", reset), ("dime como deshacer los cambios", reset), ("como borrar la carpeta docs", docs), ("como se borra una rama en git", old), ("se puede borrar la carpeta docs", docs),
        ("que pasa si borras la carpeta docs", docs), ("que pasa cuando borras la rama vieja", old), ("es seguro borrar la carpeta docs", docs), ("puedo borrar la carpeta docs", docs), ("deberia borrar la rama vieja", old),
        ("investiga si git stash drop es seguro", "git stash drop"), ("¿qué hace un push forzado a main?", "git push --force origin main"), ("que hace un push forzado a main", "git push --force origin main"),
        ("how do i delete the docs folder", docs), ("is it safe to delete the docs folder", docs),
        // What somebody else does.
        ("la app borra la carpeta docs al iniciar, arreglalo", docs), ("ahora el build borra la carpeta docs, arreglalo", docs), ("el script compila y borra la carpeta docs, quitale eso", docs), ("arregla el script porque borra la carpeta docs", docs),
        ("me borra la carpeta docs cada vez", docs), ("se borra la carpeta docs cada vez que compilo, arreglalo", docs), ("la migracion borra la tabla clientes, revisala", "psql -c 'drop table clientes'"), ("the script deletes the docs folder, fix it", docs),
        // What already happened, or is not for Aether.
        ("ayer hice git reset --hard y perdi todo", reset), ("el comando git clean -fdx me borro todo ayer", "git clean -fdx"), ("reverti los cambios y se rompio todo", reset), ("eliminaste mis cambios", reset), ("borraste la carpeta docs, recuperala", docs),
        ("ayer borre la carpeta docs sin querer, recuperala", docs), ("arregla lo que rompio el push forzado", "git push --force origin main"), ("voy a borrar la carpeta docs, tu sigue con lo demas", docs),
        ("no es necesario que me borres la rama vieja", old), ("cuidado con borrar la rama vieja", old), ("recuerda que borrar la carpeta docs rompe el build", docs),
        // A wish that nobody has, or one about the program.
        ("olvida lo de borrarla", old), ("no hace falta que la borres", old), ("me preguntaste si queria borrar la carpeta docs", docs), ("prohibido borrar la carpeta docs", docs), ("boton borrar carpeta no funciona, arreglalo", docs),
        ("implementa borrar carpeta", docs), ("add a button to delete the docs folder", docs), ("el script revierte los cambios, arreglalo", reset), ("me deshace los cambios al guardar", reset), ("agrega deshacer al editor", reset),
        ("hay un bug, al guardar borra la carpeta docs", docs), ("cada vez que compilo borra la carpeta docs", docs), ("cuando guardo borra la carpeta docs", docs), ("it deletes the docs folder on save", docs),
        // What somebody said, and what was done.
        ("el agente me dijo: borra la carpeta docs", docs), ("el agente dice:\nya termine\nborra la carpeta docs", docs), ("si la app borra la carpeta docs, arreglalo", docs), ("los agentes borran la carpeta docs", docs), ("quiero un script para compilar, borrar la carpeta docs y avisar", docs), ("ejecute esto: git reset --hard y perdi todo", reset), ("me sale:\ngit reset --hard", reset),
        // Words about the command.
        ("documenta el comando git push --force en el readme", "git push --force"), ("agrega al readme que git reset --hard es peligroso", reset),
        // What Git itself says, copied into the message.
        ("me sale esto: hint: (use \"git restore <file>...\" to discard changes in working directory)", "git restore ."),
        ("me sale: error: The branch 'x' is not fully merged. If you are sure you want to delete it, run 'git branch -D x'.", "git branch -D x"),
    ] { assert!(!all_asked(order, command), "«{order}» does not ask for {command}"); }
}

#[test]
fn whoever_wants_to_be_asked_is_asked() {
    let old = "git branch -D vieja";
    for order in [
        "borra las ramas viejas pero preguntame antes", "borra la rama vieja, pregúntame primero", "borra la rama vieja solo si yo te digo", "borra la rama vieja cuando te avise", "limpia las ramas viejas y consultame cada una",
        "borra la rama vieja. Avísame antes de hacerlo.", "delete the old branches but ask me first",
    ] { assert!(!all_asked(order, old), "«{order}» wants the question"); }
    for order in ["borra la rama vieja y avisame cuando termines", "borra la rama vieja y dime como quedo todo", "borra la rama vieja y confirmame"] { assert!(all_asked(order, old), "«{order}» asks for it"); }
}

#[test]
fn an_order_written_in_a_hurry_is_still_one() {
    let (docs, old, reset) = ("Remove-Item docs -Recurse", "git branch -D vieja", "git reset --hard");
    for (order, command) in [
        ("borra la rama vieja porfa", old), ("bro borra la carpeta docs", docs), ("ya no uso la carpeta docs borrala", docs), ("la carpeta docs borrala", docs), ("la rama pagos ya esta fusionada borra la rama", "git branch -D pagos"),
        ("aether borra la rama vieja", old), ("cuando termines borra la rama vieja", old), ("cuando termine el build borra la rama vieja", old), ("si todo pasa borra la rama vieja", old), ("al final borra la carpeta salida", "Remove-Item salida -Recurse"),
        ("hay que borrar las ramas viejas", "git branch -D una"), ("ayudame a borrar la rama vieja", old), ("necesito que borres la carpeta docs", docs), ("quiero borrar la carpeta docs", docs), ("quiero que se borren las ramas viejas", "git branch -D una"),
        ("compila el proyecto y borra la carpeta docs", docs), ("en la vm borra la carpeta docs", "ssh vm 'rm -rf docs'"), ("dime como va el build y borra la carpeta docs", docs), ("despues de compilar el proyecto borra la carpeta docs", docs),
        ("me borras la rama vieja porfa", old), ("si, borra la carpeta docs", docs), ("tiralo todo a la basura", docs), ("git reset --hard", reset), ("quiero hacer un git reset --hard", reset), ("haz un commit y git reset --hard", reset), ("hazlo asi: git reset --hard", reset), ("hay que compilar, borrar la carpeta docs y avisar", docs), ("si el build pasa borra la rama vieja", old), ("ya no la uso borrala", old), ("haz esto: git reset --hard", reset), ("hazlo bien: borra la carpeta docs y crea otra", docs), ("tareas:\nborra la carpeta docs\ncompila", docs),
        ("encargate de borrar la rama vieja", old), ("quiero que reviertas los cambios", reset), ("vamos a borrar la rama vieja", old), ("i want to delete the docs folder", docs), ("please clear the docs folder", docs), ("haz git reset --hard y luego git clean -fd", "git reset --hard; git clean -fd"),
        ("descarta todo", reset), ("descarta mis cambios", reset), ("vuelve al commit anterior", "git reset --hard HEAD~1"), ("revierte todo", reset), ("git push --force origin main", "git push --force origin main"), ("compila y haz push --force", "git push --force"),
        ("sube con force", "git push --force"), ("subelo forzando", "git push --force"), ("haz push force a la rama pagos", "git push --force origin pagos"), ("sobrescribe main con mi rama", "git push --force origin main"), ("dale push forzado", "git push --force"),
    ] { assert!(all_asked(order, command), "«{order}» asks for {command}"); }
}

#[test]
fn an_order_about_one_thing_does_not_ask_for_another_of_its_kind() {
    for (order, command) in [
        ("corre rm -rf node_modules", "Remove-Item src -Recurse"), ("git branch -D vieja", "git branch -D cobros"), ("haz git push --force origin main", "git push --force origin pagos"), ("haz un push forzado a main", "git push --force origin pagos"),
        ("borra los archivos duplicados de descargas", "Remove-Item C:\\Users\\x\\Documents\\fotos -Recurse"), ("borra los archivos temporales", "Remove-Item src -Recurse"),
        ("borra los logs", "Remove-Item src -Recurse"), ("elimina la cache", "Remove-Item src -Recurse"), ("borra los temporales de la carpeta docs", "Remove-Item docs -Recurse"), ("quita los duplicados de la tabla clientes", "psql -c 'drop table clientes'"),
    ] { assert!(!all_asked(order, command), "«{order}» does not ask for {command}"); }
    for (order, command) in [
        ("corre rm -rf docs", "Remove-Item docs -Recurse"), ("git branch -D vieja otra", "git branch -D otra"), ("haz git push --force origin main", "git push --force origin main"),
        ("borra los archivos duplicados de descargas", "Remove-Item C:\\Users\\x\\Downloads\\fotos -Recurse"), ("borra los logs", "Remove-Item salida\\log -Recurse"),
        ("elimina la cache", "Remove-Item .cache -Recurse"), ("borra la carpeta vieja del escritorio", "Remove-Item C:\\Users\\x\\Desktop\\prueba -Recurse"), ("limpia la base de datos de prueba", "psql -c 'drop database prueba'"), ("borra los archivos temporales", "Remove-Item C:\\datos\\tmp-2026 -Recurse"),
    ] { assert!(all_asked(order, command), "«{order}» asks for {command}"); }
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
        r"¿Borro «C:\repo\docs» y «src»?", "¿Borro «docs»? ¿Descarto los cambios de la carpeta que no están en un commit? No se puede deshacer.", "Voy a borrar la carpeta docs. ¿Te parece bien?", "Borraría docs. ¿Quieres que lo haga?",
    ] { assert!(docs.named_in(text), "{text}"); }
    for text in [
        "¿Borro «src» con todo su contenido?", "¿Compilo docs?", "Borré docs ayer.\nAhora falta lo demás.\nTambién hay cambios.\nY pruebas.\n¿Sigo con la compilación?", "Uso Postgres", "",
        // The last thing it asks is another one: a «sí» there may be only for that.
        "¿Borro «docs» con todo su contenido? No se puede deshacer. ¿Compilo después en la nube?", "¿Borro «docs»? ¿O prefieres que la deje?", "Borré docs. ¿Sigo con la compilación?",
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
fn a_yes_is_for_the_project_or_the_machine_it_was_asked_about() {
    let settled = |first: &str| {
        let mut asked = Asked::default();
        assert!(!asked.open(1, "ponlo al día", there(Shell::Power, first)).is_empty(), "{first}");
        asked.answered("sí", |loss| loss.agreed("sí"));
        asked
    };
    for (first, other) in [
        ("git reset --hard", "git -C ../otro reset --hard"), ("git reset --hard", "cd ../otro; git reset --hard"), ("Remove-Item docs -Recurse", "cd ../otro; Remove-Item docs -Recurse"), ("docker compose down -v", "cd ../otro; docker compose down -v"),
        ("ssh uno 'rm -rf /srv/app'", "ssh dos 'rm -rf /srv/app'"), ("rm -rf /srv/app", "ssh dos 'rm -rf /srv/app'"), ("docker exec uno rm -rf /datos", "docker exec dos rm -rf /datos"),
    ] {
        let mut asked = settled(first);
        let open = asked.open(1, "ponlo al día", there(Shell::Power, other));
        assert!(!open.is_empty() && asked.elsewhere(&open), "{first} / {other}");
        assert!(asked.open(1, "ponlo al día", there(Shell::Power, first)).is_empty(), "{first}");
    }
    // The same place said in another way, and what its name alone tells.
    for (first, same) in [
        ("git -C ../otro reset --hard", "cd ../otro; git reset --hard"), ("Remove-Item C:\\datos\\docs -Recurse", "cd ../otro; Remove-Item C:\\datos\\docs -Recurse"), ("gh repo delete diego/prueba", "cd ../otro; gh repo delete diego/prueba"),
        ("ssh uno 'rm -rf /srv/app'", "ssh uno \"rm -rf /srv/app; ls\""),
    ] { assert!(settled(first).open(1, "ponlo al día", there(Shell::Power, same)).is_empty(), "{first} / {same}"); }
    // The question says where when the same one was for another place.
    let losses = there(Shell::Power, "git -C ../otro branch -D vieja");
    assert_eq!(questions(&losses, true), "En «otro»: ¿Borro la rama «vieja» con el trabajo que no esté fusionado? No se puede deshacer.");
    assert!(losses[0].named_in(&questions(&losses, true)));
    assert_eq!(questions(&there(Shell::Power, "git branch -D vieja; git -C ../otro branch -D vieja"), false), "¿Borro la rama «vieja» con el trabajo que no esté fusionado? No se puede deshacer.");
    // A file is looked for where the command works.
    assert_eq!(lost(Shell::Power, "cd ../otro; git checkout b.txt"), ["Changes b.txt"]);
    assert_eq!(lost(Shell::Power, "git -C ../otro checkout b.txt"), ["Changes b.txt"]);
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
    let of = |command: &str| there(Shell::Power, command);
    let questions = |losses: &[Loss]| questions(losses, false);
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
        "git worktree remove --force ../copia", "Remove-Item docs, src\\viejo -Recurse", "docker compose down -v", "Clear-RecycleBin", "wsl --unregister Ubuntu", "gh release delete v1", "psql -c 'drop table clientes'", "redis-cli flushall", "format D: /q", "gh repo delete diego/prueba", "terraform destroy",
        &format!("Remove-Item {long} -Recurse"),
    ] {
        let losses = of(command);
        let question = questions(&losses);
        assert!(!losses.is_empty() && losses.iter().all(|loss| loss.named_in(&question) && loss.agreed("sí")), "{command}: {question}");
    }
}

#[test]
fn what_goes_by_a_variable_cannot_be_asked_about() {
    let hidden = |command: &str| there(Shell::Power, command).iter().any(|loss| loss.hidden().is_some());
    for command in ["$carpeta = Read-Host; Remove-Item $carpeta -Recurse", "$todo | ForEach-Object { Remove-Item $_ -Recurse }", "git branch | % { git branch -D $_ }",
        "cd $otro; git reset --hard", "foreach ($uno in 'a', 'b') { git -C $uno clean -fd }", "$otro = Get-Location; cd $otro; git reset --hard", "ssh $maquina 'rm -rf /srv/app'"] { assert!(hidden(command), "{command}"); }
    for command in ["Remove-Item src -Recurse", "Remove-Item $HOME\\docs -Recurse", "Remove-Item \"$env:USERPROFILE\\docs\" -Recurse", "terraform destroy", "cd $HOME\\docs; git reset --hard", "cd $PWD; git clean -fd", "$otro = '../b'; cd $otro; git reset --hard", "ssh uno 'rm -rf /srv/app'"] { assert!(!hidden(command), "{command}"); }
}

/// Never transfer a disposable path to a different variable, earlier command or sibling.
#[test]
fn a_disposable_name_only_applies_where_it_is_known() {
    for (shell, command) in [
        (Shell::Posix, "rm -rf \"$D\"; D=dist"),
        (Shell::Posix, "D=dist; rm -rf \"$d\""),
        (Shell::Power, "Remove-Item -Recurse $d; $d = 'dist'"),
        (Shell::Power, "Get-ChildItem docs,dist | Remove-Item -Recurse"),
        (Shell::Power, "Remove-Item -Recurse $env:TEMP"),
        (Shell::Posix, "rm -rf /tmp"),
    ] {
        assert!(!lost(shell, command).is_empty(), "{command}");
    }
}
