use super::*;
use crate::assistant::SECRET_PREFIXES;

const COMMIT: &str = "3f2a9c1d4e5b6a7f8091a2b3c4d5e6f708192a3b";

#[test]
fn ids_long_names_flags_and_counts_are_no_secrets_in_a_command() {
    for command in [
        "Get-CimInstance Win32_PerfFormattedData_PerfProc_Process | Select-Object Name, PercentProcessorTime",
        &format!("git show {COMMIT}"), &format!("git diff {COMMIT}..main --stat"), &format!("docker run app@sha256:{COMMIT}{}", &COMMIT[..24]),
        &format!("docker build --build-arg COMMIT={COMMIT} ."), "gh api repos/x/y/actions/runs/123e4567-e89b-12d3-a456-426614174000", "echo 123e4567-e89b-12d3-a456-426614174000",
        "git checkout -b feature/2026-12-31-arreglar-el-refresco-de-la-sesion-del-usuario-2", "git push -u origin aether/autonomia-comandos-del-agente-principal-09a6e4",
        "git push -u origin x", "git push --set-upstream origin main", "python -u x.py", "git push origin fix-token-refresh", "git push origin fix-token:fix-token", "git fetch origin token-rotation:token-rotation",
        "docker run -u 1000:1000 app", "sudo -u postgres psql", "Copy-Item .env.example .env", "docker login --password-stdin", "gcloud auth login --cred-file=key.json",
        "$token = Get-Content .env", "$password = Read-Host -AsSecureString", "docker run -v ${PWD}:/app -v $PWD:/src app", "docker run -v %cd%:/app app", "curl -H \"Authorization: Bearer $env:GITHUB_TOKEN\" https://api.github.com",
        "npm test -- --testNamePattern token", "cargo test token_count", "Select-String -Pattern 'token:' src", "gh auth status --show-token", "git clone ssh://git@github.com/x/y.git", "$env:GOOGLE_APPLICATION_CREDENTIALS = 'C:\\claves\\x.json'",
        "kubectl get secret app -o name", "llm --max-tokens 4096", "git commit -m 'basic auth for the panel'", "export PGPASSWORD=$DB_PASS",
    ] { assert_eq!(redact_command(command), command); }
}

#[test]
fn ids_long_names_and_counts_are_no_secrets_in_an_output() {
    for output in [
        &format!("commit {COMMIT}\nAuthor: Ana <ana@example.com>"), " * [new branch]      fix-token-refresh -> fix-token-refresh\nbranch 'fix-token-refresh' set up to track 'origin/fix-token-refresh'.",
        "\"total_tokens\": 1234, \"max_tokens\": 4096, \"prompt_tokens_details\": null", "SyntaxError: Unexpected token: name (foo)", "error: expected one of `;`, found token: `}`",
        &format!("integrity: {COMMIT}{}", &COMMIT[..24]), "test assistant::tokenizer::tests::a_token_is_counted_once_per_word_12 ... ok", "Win32_PerfFormattedData_PerfProc_Process 12",
        "e.key === 'ArrowDown'", "libagent_radar_lib-a58803c4e4ba59a3.rmeta", "remote: https://github.com/x/y/pull/new/aether/autonomia-comandos-del-agente-09a6e4", "PWD=/home/ana/proyecto",
        "\"primary_key\": \"id\"", "usage: tool [--token-file FILE] [--password-stdin]", "credentials: none", "{\"input_tokens\":1000,\"output_tokens\":30}", "let token = tokens.next();",
        "CompatKey::Required => Self::NeedsKey => \"pega la clave\"", "const ACTIVITY_KEY_NAME: &str = \"Ctrl+O\";",
    ] { assert_eq!(redact_output(output), output); }
}

#[test]
fn every_known_key_format_is_caught_wherever_it_stands() {
    for (prefix, least) in SECRET_PREFIXES {
        let key = format!("{prefix}{}", "a1B2c3D4e5F6g7H8i9J0k1L2".chars().take(least.max(20)).collect::<String>());
        for text in [
            key.clone(), format!("echo {key}"), format!("curl -H 'X-Any: {key}' https://x"), format!("tool --opt={key}"), format!("NAME={key} tool"), format!("git push origin {key}:main"),
            format!("\"id\": \"{key}\""), format!("https://{key}@github.com/x/y.git"), format!("$x = '{key}'"), format!("tool -u {key}"),
        ] {
            for masked in [redact_command(&text), redact_output(&text)] { assert!(!masked.contains(&key) && masked.contains("[redacted]"), "{text} -> {masked}"); }
        }
    }
}

#[test]
fn a_value_under_a_secrets_name_a_header_and_a_login_are_caught() {
    for (command, hidden) in [
        ("curl -H \"Authorization: Bearer abc123def456\" https://api.x.com", "abc123def456"), ("curl -H 'X-Api-Key: 9f8e7d6c' https://x", "9f8e7d6c"), ("curl -H 'X-Auth-Token:9f8e7d6c' https://x", "9f8e7d6c"),
        ("curl -u ana:hunter2 https://x", "hunter2"), ("curl.exe --user ana https://x", " ana "), ("tool -u ana:hunter2", "hunter2"), ("docker run -e DB_PASSWORD=hunter2 app", "hunter2"),
        ("PGPASSWORD=hunter2 psql", "hunter2"), ("tool --password hunter2 x", "hunter2"), ("tool --token=abc123", "abc123"), ("helm install --set=auth.token=abc123 x", "abc123"), ("git clone https://ana:hunter2@github.com/x/y", "hunter2"),
        ("$password = \"hunter2\"", "hunter2"), ("$env:API_KEY = 'zz-top-99'", "zz-top-99"), ("tool --api-key abc", "abc"), ("echo \"password: swordfish\"", "swordfish"), ("TOKEN_PROD=q7w8e9r0t1 deploy", "q7w8e9r0t1"),
        ("tool --token my-value", "my-value"), ("TOKEN=my-value tool", "my-value"), ("TOKEN=\"my-value\" tool", "my-value"), ("echo '{\"token\":\"q7w8e9\"}'", "q7w8e9"),
    ] {
        let masked = redact_command(command);
        assert!(!masked.contains(hidden) && masked.contains("[redacted]"), "{command} -> {masked}");
    }
    for (output, hidden) in [
        ("DB_PASSWORD=hunter2\nPORT=3000", "hunter2"), ("{\"access_token\": \"abcd1234efgh5678\"}", "abcd1234efgh5678"), ("password: swordfish", "swordfish"), ("Set-Cookie: session_secret=q1w2e3", "q1w2e3"),
        ("aws_secret_access_key = wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY", "wJalr"), ("found wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY here", "wJalr"), ("id 9Qx7bT2mK4vN8pR1sW5yZ3cF6hJ0dL9gA2eU", "9Qx7"),
        ("-----BEGIN RSA PRIVATE KEY-----\nMIIE\n-----END RSA PRIVATE KEY-----", "MIIE"), ("TOKEN_PROD: q7w8e9r0t1", "q7w8e9r0t1"), ("saved token=my-secret-value", "my-secret-value"),
        ("password = hunter2", "hunter2"), ("{\"pin_token\":123456}", "123456"),
    ] {
        let masked = redact_output(output);
        assert!(!masked.contains(hidden) && masked.contains("[redacted"), "{output} -> {masked}");
    }
    assert!(redact_output("DB_PASSWORD=hunter2\nPORT=3000").ends_with("\nPORT=3000"), "what stands beside it is still read");
}

#[test]
fn a_variable_that_holds_a_secret_is_known_by_its_name() {
    for text in ["-H \"Authorization: $env:GITHUB_TOKEN\"", "${API_KEY}", "%DB_PASSWORD%", "$token"] { assert!(secret_references(text).is_some(), "{text}"); }
    for text in ["$env:USERPROFILE", "$PWD/x", "${HOME}", "%PATH%", "$tokenizer", "cuesta 5$", "$env:TOKEN_FILE", "100%"] { assert_eq!(secret_references(text), None, "{text}"); }
}
