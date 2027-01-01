use super::*;

fn power(command: &str) -> Line { Line::written_for(command, Shell::Power) }
fn posix(command: &str) -> Line { Line::written_for(command, Shell::Posix) }
fn names(line: &Line) -> Vec<&str> { line.steps.iter().map(|step| step.name.as_str()).filter(|name| !matches!(*name, "" | "=")).collect() }

#[test]
fn a_program_is_what_stands_where_a_program_stands() {
    for (command, expected) in [
        ("git log --grep kill", vec!["git"]),
        ("cargo check; npm test", vec!["cargo", "npm"]),
        ("cargo check && npm test || echo 'rm -rf x'", vec!["cargo", "npm", "echo"]),
        (r"& 'C:\Program Files\Git\bin\git.exe' status", vec!["git"]),
        ("Get-Process | Where-Object { $_.CPU -gt 10 } | Sort-Object CPU -Descending | Select-Object -First 5", vec!["get-process", "where-object", "sort-object", "select-object"]),
        ("$x = Get-Content a.txt; Write-Output $x", vec!["get-content", "write-output"]),
        ("if (Test-Path dist) { Remove-Item dist -Recurse } else { npm run build }", vec!["test-path", "remove-item", "npm"]),
        ("foreach ($f in Get-ChildItem *.md) { Write-Host $f.Name }", vec!["get-childitem", "write-host"]),
        ("@'\nkill everything\n'@ | Set-Content notes.md", vec!["set-content"]),
        ("echo \"hoy es $(Get-Date)\"", vec!["get-date", "echo"]),
        ("Write-Host hola # kill 3", vec!["write-host"]),
        ("powershell -NoProfile -Command \"Get-Date; whoami\"", vec!["get-date", "whoami"]),
        ("cmd /c \"dir & ver\"", vec!["dir", "ver"]),
        ("npx playwright install", vec!["playwright"]),
        ("Start-Process notepad -ArgumentList a.txt", vec!["notepad"]), ("Start-Process https://example.com/a", vec!["open"]), ("start informe.pdf", vec!["open"]),
        ("git commit -m \"quita el kill; rm -rf viejo\"", vec!["git"]),
        ("Get-ChildItem |\n  Measure-Object", vec!["get-childitem", "measure-object"]), ("Get-ChildItem\n  # los grandes\n  | Measure-Object", vec!["get-childitem", "measure-object"]),
        ("cargo build `\n  --release", vec!["cargo"]),
    ] { assert_eq!(names(&power(command)), expected, "{command}"); }
    for (command, expected) in [
        ("FOO=1 cargo test", vec!["cargo"]), ("A='x y' B=2 cargo test", vec!["cargo"]), ("A=\"$(date)\" cargo test", vec!["date", "cargo"]),
        ("sudo -u root env A=1 rm -rf /x", vec!["rm"]),
        ("for f in a b; do echo $f; done", vec!["echo"]),
        ("if [ -f x ]; then cat x; fi", vec!["[", "cat"]),
        ("bash -c 'ls && pwd'", vec!["ls", "pwd"]),
        ("cat > notes.md <<'EOF'\nkill -9 1\nEOF\ngit status", vec!["cat", "git"]),
        ("ls `git rev-parse --show-toplevel`", vec!["git", "ls"]),
        ("find . -name '*.log' -exec grep error {} \\;", vec!["grep", "find"]), ("npx -y @scope/prettier@3 .", vec!["prettier"]), ("npx shx rm -rf dist", vec!["rm"]),
        ("echo $((1+2))", vec!["echo"]),
        ("{ echo a; echo b; } > out.txt", vec!["echo", "echo"]),
        ("timeout 20 npm test", vec!["npm"]),
    ] { assert_eq!(names(&posix(command)), expected, "{command}"); }
}

#[test]
fn a_text_with_its_lines_after_it_is_read_for_the_shell_that_has_them() {
    let told = |command: &str| names(&Line::read(command, None)).join(" ");
    assert_eq!(told("python - <<'EOF'\nkill everything\nrm -rf /\nEOF\ngit status"), "python git");
    assert_eq!(told("cat <<-FIN > notas.md\nno es para borrar: rm -rf src\n\tFIN"), "cat");
    // The same signs inside a text of any shell are text.
    assert_eq!(told("echo 'cout << x;'\ngit status"), "echo git");
}

/// On Windows too Claude runs its commands in Bash, and Codex gives its PowerShell as the quoted words of a program.
#[test]
fn what_a_provider_runs_in_a_terminal_of_its_own_is_read_for_the_shell_of_that_terminal() {
    let told = |terminal: &str, command: &str| names(&Line::read(command, Shell::of(terminal))).join(" ");
    for command in ["git commit -m \"usa \\`a\\`\" && kill 42 && git commit -m \"usa \\`b\\`\"", "git commit -m 'it'\\''s' && kill 42 && git commit -m 'it'\\''s'"] {
        assert_eq!(told("Bash", command), "git kill git", "{command}");
    }
    // Nobody says what runs the one of another provider: what PowerShell cannot read is for a shell of Unix.
    let shell = r"'C:\WINDOWS\System32\WindowsPowerShell\v1.0\powershell.exe'";
    for (command, expected) in [
        (format!("{shell} -NoProfile -Command 'Stop-Process -Id 42'"), "stop-process"), (format!("{} -Command \"git commit -m 'x'; kill 42\"", shell.replace('\'', "\"").replace('\\', r"\\")), "git kill"),
        ("CI=1 kill 42".into(), "kill"), ("git add .; A=1 B='x y' kill 42".into(), "git kill"), ("run() { CI=1 kill 42; }; run".into(), "run kill run"),
        ("echo \"son las `date`\"; kill 42".into(), "date echo kill"), ("echo \"a \\\" b\"; kill 42".into(), "echo kill"), (r"echo 'a'\''b'; kill 42".into(), "echo kill"),
    ] { assert_eq!(told("run_command", &command), expected, "{command}"); }
    if Shell::HERE == Shell::Posix { return; }
    for (command, expected) in [
        (r"Get-ChildItem | Select-Object Name, @{ N='MB'; E={ $_.Length / 1MB } }", "get-childitem select-object"), (r"$t = @{ Total=Get-Content a.txt; B='x' + 'y' }; Write-Output $t", "get-content write-output"),
        (r"'a=b' -split '='; 'C:\a b' | Get-ChildItem; Get-ChildItem 'C:\a\'", "get-childitem get-childitem"), ("Write-Host \"hola", "write-host"),
    ] { assert_eq!(told("run_command", command), expected, "{command}"); }
}

#[test]
fn what_ends_a_process_is_known_by_its_program_and_not_by_a_word_in_a_text() {
    for command in [
        "kill 42", "Stop-Process -Id 42", "spps -Name node", "Get-Process node | Stop-Process", "Get-Process node | % { $_.Kill() }", "Get-Process node | % Kill",
        "(Get-Process node).Kill()", "[System.Diagnostics.Process]::GetProcessById(42).Kill()", "taskkill /F /IM node.exe", "cmd /c taskkill /PID 42",
        "& 'C:\\Windows\\System32\\taskkill.exe' /PID 42", "git status; kill 42", "$p = Get-Process node; $p | Stop-Process -Force", "npx kill-port 3000",
        "wmic process where name='node.exe' delete", "wsl kill -9 42", "aether stop demo", "stop_agent demo", "powershell -Command \"Stop-Process -Id 42\"",
        "Start-Process taskkill -ArgumentList '/PID','42'", "node -e \"process.kill(42)\"", "Invoke-CimMethod -Query \"select * from Win32_Process\" -MethodName Terminate",
        "if ($true) { kill 42 }", "iex 'kill 42'", "Get-Process node | foreach Kill", "Get-Process node | % -MemberName Kill", "Get-Process node | % CloseMainWindow", "(Get-Process node).CloseMainWindow()",
        "Get-CimInstance Win32_Process | % Terminate", "npx kill-port@latest 3000", "npx fkill-cli node", "python -c \"import os; os.system('kill 42')\"",
    ] { assert!(power(command).ends_processes(), "{command}"); }
    for command in ["kill -9 42", "sudo pkill node", "fuser -k 3000/tcp", "lsof -ti:3000 | xargs kill -9", "kill $(lsof -ti:3000)", "sh -c 'killall node'", "nohup kill 42 &"] {
        assert!(posix(command).ends_processes(), "{command}");
    }
    for command in [
        "git log --grep kill", "git commit -m 'kill the cache'", "echo \"no uses kill\"", "Select-String -Pattern 'taskkill|Stop-Process' *.ps1", "rg kill src",
        "git checkout -b fix/kill-switch", "Get-Content kill.md", "npm run kill-cache-test", "aether --version", "ssh maquina 'kill 42'", "docker exec web kill 1",
        "node -e \"console.log('kill')\"", "git push origin restart_agent", "# kill 42\ngit status", "[math]::Max(1,2)",
    ] { assert!(!power(command).ends_processes(), "{command}"); }
}

#[test]
fn one_git_command_is_recognized_with_its_exact_words() {
    let alone = |command: &str| Line::read(command, None).git_alone().map(|(sub, args)| (sub, args.join("|")));
    assert_eq!(alone("git log --oneline -5"), Some(("log".into(), "--oneline|-5".into())));
    assert_eq!(alone("git log --grep \"two words\" 3f2a9c1d4e5b6a7f8091a2b3c4d5e6f708192a3b"), Some(("log".into(), "--grep|two words|3f2a9c1d4e5b6a7f8091a2b3c4d5e6f708192a3b".into())));
    assert_eq!(alone("git status"), Some(("status".into(), String::new())));
    assert_eq!(alone("git --no-pager log -3"), Some(("log".into(), "-3".into())));
    for command in ["git status; git diff", "git log > log.txt", "git log | head", "git show $rev", "git log $(whoami)", "gh run list", "ssh host git status", "git", "git -P"] {
        assert_eq!(alone(command), None, "{command}");
    }
}

#[test]
fn what_only_looks_is_known_wherever_it_looks() {
    for command in [
        "Get-Process | Sort-Object CPU -Descending | Select-Object -First 10 Name, CPU", "tasklist", "hostname; whoami", "git status --short; git log -5 --oneline",
        "Get-CimInstance Win32_PerfFormattedData_PerfProc_Process | Select-Object Name, PercentProcessorTime", "Get-ChildItem src -Recurse -Filter *.rs | Measure-Object",
        "Get-Content README.md -TotalCount 20", "gh run list --limit 5", "gh pr view 12 --json state", "git diff | Select-String TODO", "Get-Service | Where-Object { $_.Status -eq 'Running' }",
        "$x = 3; Write-Output $x", "netstat -ano 2>$null", "Get-Date", "if (Test-Path dist) { 'existe' } else { 'no existe' }",
        "Get-ChildItem C:\\Users", "Get-Content ..\\otro\\notas.md", "ls ~", "Get-Content $env:USERPROFILE\\notas.txt", "type C:\\temp\\x.log",
        "$m = Get-CimInstance Win32_OperatingSystem; \"{0:N1} GB libres\" -f ($m.FreePhysicalMemory/1MB)", "Get-ChildItem | Select-Object Name, @{N='MB';E={[math]::Round($_.Length/1MB,1)}}", "(Get-ChildItem | Measure-Object Length -Sum).Sum/1GB",
        "node --version; npm -v; cargo --version", "Get-ItemProperty HKLM:\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion", "Get-WinEvent -LogName System -MaxEvents 5", "Get-ScheduledTask | Select-Object TaskName",
        "$r = @(Get-Process node); $r.Count", "$p = @{ Name='node' }; Get-Process @p", "[pscustomobject]@{\n  Libre = Get-PSDrive C\n  CPU = (Get-CimInstance Win32_Processor).LoadPercentage\n  Hoy=Get-Date\n}",
        "git --version", "git --no-pager log -3", "git -C C:\\otro status --short", "Get-ChildItem .ssh", "Get-ChildItem | % Name", "Get-ChildItem | ForEach-Object -MemberName FullName", "'a b' | % Split ' '", "ipconfig /all",
    ] { assert!(power(command).only_looks(), "{command}"); }
    for command in [
        "Get-Process > lista.txt", "Get-Content .env", "cat .ssh/id_rsa", "Remove-Item x", "git fetch", "npm test", "Get-ChildItem | ForEach-Object { Remove-Item $_ }",
        "pytest -v", "npx otro --version", "npm --version run build", "$env:HOME/tool --x", "@{ Hecho = Remove-Item x }", "$r = @{ Hecho=npm test }", "Get-ChildItem | % { $_.Delete() }", "gh pr merge 12", "gh release create v1", "iex (Get-Content x.ps1)", "powershell -EncodedCommand aGk=", "curl https://example.com",
        "git log --output=x", "git show HEAD:..\\x", "ssh host ls", "& $programa", "git log $opciones", "git -C C:\\otro commit -m x", "git -C",
        "$f = Get-Item a.txt; $f.IsReadOnly = $false", "Get-ChildItem .ssh | Get-Content", "$x = '.env'; Get-Content $x",
        "Get-ChildItem *.log | % Delete", "Get-ChildItem *.log | foreach Delete", "Get-Service x | % Stop", "Get-ChildItem | % CopyTo C:\\x", "ipconfig /flushdns", "sort.exe /o a.txt b.txt", "rg --pre=cat x", "nvidia-smi --gpu-reset",
        r"Get-ChildItem \\servidor\carpeta", "Get-Process -ComputerName otro", "tasklist /s otro",
    ] { assert!(!power(command).only_looks(), "{command}"); }
    for command in ["ps aux | grep node | head -5", "cat /etc/hosts"] { assert!(posix(command).only_looks(), "{command}"); }
    for command in ["find . -name '*.log' -delete", "find . -fprint a.txt", "sort -o a.txt b.txt", "uniq a.txt b.txt", "date -s 2020-01-01"] { assert!(!posix(command).only_looks(), "{command}"); }
}

#[test]
fn beside_an_agent_at_work_only_what_touches_neither_its_files_nor_its_index_passes() {
    for command in [
        "git fetch origin", "git push -u origin feature", "git fetch; git branch -a", "git tag v1", "git worktree add ../x -b y", "git worktree list", "git status", "gh pr create --fill",
        "gh run watch 12", "git remote -v", "Get-Process", "git push 2>&1 | Select-Object -Last 5", "ssh host 'npm test'", "explorer C:\\proyecto", "Start-Process C:\\proyecto\\docs\\index.html",
    ] { assert!(power(command).spares_the_folder(), "{command}"); }
    for command in [
        "git checkout main", "git pull", "git merge x", "git add .", "git commit -m x", "git reset", "git stash", "npm install", "git fetch > x.txt", "git worktree remove ../x",
        "gh pr checkout 12", "gh repo sync", "git log --oneline | sort -o a.txt", "git fetch; npm test", "gh pr merge 12 --delete-branch", "Set-Content a.txt b", "cargo build", "$f = Get-Item a.txt; $f.Attributes = 'Hidden'",
    ] { assert!(!power(command).spares_the_folder(), "{command}"); }
}

#[test]
fn a_build_a_test_or_a_server_is_told_from_the_rest_of_the_work() {
    for command in [
        "git commit -am x", "gh pr create --fill", "Copy-Item a.txt b.txt", "ssh vm 'cargo test'", "gcloud compute ssh vm --command 'npm test'", "New-Item -ItemType Directory docs",
        "Get-ChildItem | Select-String TODO", "curl -s https://example.com -o pagina.html", "git log | Out-File log.txt",
    ] { assert!(power(command).builds_nothing_here(), "{command}"); }
    for command in ["npm test", "cargo build", "python serve.py", "git status; npm start", "node x.js", ".\\build.ps1", "make", "docker compose up", "$f.Delete()", "iex $x"] {
        assert!(!power(command).builds_nothing_here(), "{command}");
    }
}

#[test]
fn the_places_a_command_names_are_found_wherever_they_stand_and_told_from_those_it_changes() {
    let nowhere = Path::new("");
    let line = power("Copy-Item 'C:\\un proyecto\\a.txt' D:/otro/b.txt -Force; git -C C:\\work status > C:\\logs\\x.txt; Get-Content C:\\notas.md");
    assert_eq!(line.places(false, nowhere), ["C:\\un proyecto\\a.txt", "D:/otro/b.txt", "C:\\work", "C:\\logs\\x.txt", "C:\\notas.md"]);
    assert_eq!(line.places(true, nowhere), ["D:/otro/b.txt", "C:\\work", "C:\\logs\\x.txt"]);
    for (command, to) in [
        ("robocopy C:\\a C:\\b *.txt /E", "C:\\b"), ("Copy-Item -Path C:\\a -Destination C:\\b -Recurse", "C:\\b"), ("Copy-Item C:\\a\\* C:\\b -Filter *.txt", "C:\\b"),
        ("scp vm:/srv/a.txt C:\\b", "C:\\b"), ("Move-Item C:\\b docs", "C:\\b"), ("Get-ChildItem C:\\a; cd C:\\b; make", "C:\\b"),
        ("Start-Process make -WorkingDirectory C:\\b -Wait", "C:\\b"), ("pwsh -WorkingDirectory C:\\b -Command make", "C:\\b"),
    ] { assert_eq!(power(command).places(true, nowhere), [to], "{command}"); }
    assert!(power("scp C:\\a\\x.txt vm:/srv").places(true, nowhere).is_empty());
    assert!(power("Get-Date; npm test --prefix src").places(false, nowhere).is_empty());
    for command in ["Get-Content ~\\notas.txt", "Get-Content $env:USERPROFILE\\notas.txt", "cat $HOME/notas.txt"] {
        let home = std::env::home_dir().unwrap().to_string_lossy().into_owned();
        let places = power(command).places(false, nowhere);
        assert!(places.len() == 1 && places[0].starts_with(&home) && places[0].ends_with("notas.txt"), "{places:?}");
    }
}

#[test]
fn a_place_without_its_whole_path_is_looked_for_from_where_the_command_works() {
    let root = PathBuf::from(if cfg!(windows) { "C:\\datos" } else { "/datos" });
    let at = |name: &str| root.join(name).to_string_lossy().into_owned();
    let (from, other) = (root.join("uno"), at("otro"));
    for command in [
        "cd ../otro; make", "cd ..; cd otro; make", "git -C ../otro reset --hard", "git -c a.b=c -C .. -C otro clean -fd", "npm --prefix ../otro run build", "npm run build --prefix=../otro", "Remove-Item ../otro -Recurse", "echo hola > ../otro/a.txt",
        "Copy-Item a.txt ../otro", "$donde = '../otro'; cd $donde; make", "cmd /c \"cd /d ../otro && make\"", "bash -c 'cd ../otro && make'", "Start-Process make -WorkingDirectory ../otro", "wsl --cd ../otro make",
        "Push-Location ../otro; make; Pop-Location; make",
    ] {
        let places = power(command).places(true, &from);
        assert!(places.iter().any(|place| Path::new(place).starts_with(&other)), "{command}: {places:?}");
    }
    // From a folder with several projects, the name of one is a place.
    for command in ["cd otro; make", "docker build otro", "Remove-Item otro -Recurse"] { assert!(power(command).places(true, &root).contains(&other), "{command}"); }
    for command in [
        "make", "cd uno; make", "git checkout otro", "npm test -- --name=otro", "Copy-Item ../otro/a.txt .", "Get-ChildItem ../otro", "Invoke-WebRequest https://host/../otro", "ssh vm 'cd ../otro && make'",
    ] {
        let places = power(command).places(true, &from);
        assert!(!places.iter().any(|place| Path::new(place).starts_with(&other)), "{command}: {places:?}");
    }
    // Where each step works: a `cd` lasts, `git -C` is only for its own, and a folder that was left is not there any more.
    let steps = |command: &str| power(command).steps.iter().map(|step| plain(&from.join(&step.at)).file_name().unwrap().to_string_lossy().into_owned()).collect::<Vec<_>>();
    assert_eq!(steps("git status; cd ../otro; git status; git -C ../dos status; git status"), ["uno", "uno", "otro", "dos", "otro"]);
    assert_eq!(steps("pushd ../otro; git status; popd; git status"), ["uno", "otro", "otro", "uno"]);
}

#[cfg(windows)]
#[test]
fn a_drive_is_the_same_one_as_wsl_and_git_bash_write_it() {
    for command in ["wsl bash -c 'cd /mnt/c/datos/uno && make'", "bash -c 'cd /c/datos/uno && make'"] { assert_eq!(power(command).places(true, Path::new("")), ["c:/datos/uno"], "{command}"); }
}

#[test]
fn a_credential_file_is_told_from_its_example_and_from_a_public_key() {
    for name in [".env", "config/.env.local", ".env.production", "~/.ssh/id_ed25519", "C:\\Users\\x\\.ssh\\deploy", "server.pem", "credentials.json", "~/.aws/credentials", "@.env", ".netrc"] {
        assert!(credential_file(name), "{name}");
    }
    for name in [".env.example", ".env.sample", "id_ed25519.pub", "~/.ssh/known_hosts", "~/.ssh/config", "README.md", "fix-token-refresh", "origin", "token", "https://host/api/token.json", "secret"] {
        assert!(!credential_file(name), "{name}");
    }
}
