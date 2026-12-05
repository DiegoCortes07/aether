# AGY usage from a real Windows GUI parent

The direct GUI launch **must not be declared window-safe from this experiment**: attempt 1
detected a new Windows Terminal top-level window marked visible. Attribution is temporal,
not a causal process trace (see limitations). Successful JSON output alone cannot establish
a window-free launch. **Keep `agy_usage::ENABLED = false`.** No product code or user configuration
was changed. This report covers handoff `320114` only.

## Scope and method

- Date: 2026-12-04 in America/Santiago (2026-12-05 UTC).
- Base: `f6057ff149d370b5ce6099eeac76ec06ff50c84c`.
- OS: Windows NT 10.0.26300.0, x64 .NET Framework launcher.
- Native target: `%LOCALAPPDATA%\agy\bin\agy.exe`, SHA-256
  `1F9BB9C4F41F20AF8DD1F9ABEDBC9D05C11C52C0CDCD84F8EBA17F444A2DC826`.
  Its file/product version resource was empty; no CLI version was inferred.
- [Probe source](../scripts/diagnostics/agy-gui-probe.cs): compiled with `/target:winexe`
  and `/platform:x64`; the executable's PE `Subsystem` was read back as **2 (Windows GUI)**.
  No `FreeConsole` call is used. Every attempt recorded `GetConsoleWindow() = 0` and
  `GetConsoleProcessList() = 0` (`ERROR_INVALID_HANDLE = 6`).
- Launch method **G**: GUI process → native `CreateProcessW` with the absolute executable
  and arguments `usage --json`, flags `0x08000004` (`CREATE_NO_WINDOW | CREATE_SUSPENDED`),
  assign to a fresh Job Object, then `ResumeThread`. No `cmd.exe` is used by the launcher.
  Stdin is `NUL`; stdout/stderr go to private files in a fresh temporary working directory.
- Observe the current desktop with `EVENT_OBJECT_SHOW`/`SetWinEventHook`, an active message
  pump, and `EnumWindows`/`IsWindowVisible` polling (nominal 10 ms). Record new visible
  top-level `(HWND, PID)` pairs relative to each attempt's baseline, without window titles.
  Continue observing for one second after the job finishes; bound each run to 40 seconds.
- Read `JOBOBJECT_BASIC_ACCOUNTING_INFORMATION.TotalProcesses`, including processes that
  already exited. Descendants = total minus the initial AGY process. No breakaway flags
  or job breakaway limits are enabled. These are lifetime counts, not sampled PID counts.
- Five sequential AGY attempts, with 30 seconds between completed attempts. Another
  worktree's verification occupied the build semaphore; this worktree's quick check queued
  behind it. Durations are observations under ambient load, not a performance benchmark.

## Calibration and observations

Before AGY, a positive control launched this GUI executable as a child. That child showed
a small form for 500 ms, started one short-lived descendant, and exited with **23**.
The observer detected **one** new visible form via `EVENT_OBJECT_SHOW`; the Job counted
**two** processes, then zero active. The control assertion and launcher both exited **0**.
This validates the observation path and lifetime descendant count, not universal coverage.

| Attempt | Start UTC | AGY exit | New visible-flag windows | Total/descendants | Process ms | Max poll gap ms | Method | Limitations |
|---|---|---:|---:|---:|---:|---:|---|---|
| 1 | 02:07:26 | 0 | 2 (Terminal + internal pseudoconsole) | 10/9 | 4638 | 37 | G | 1-5 below |
| 2 | 02:08:02 | 0 | 0 | 7/6 | 3738 | 34 | G | 1-5 below |
| 3 | 02:08:37 | 0 | 0 | 7/6 | 4054 | 39 | G | 1-5 below |
| 4 | 02:09:13 | 0 | 0 | 7/6 | 3930 | 27 | G | 1-5 below |
| 5 | 02:09:49 | 0 | 0 | 7/6 | 3603 | 29 | G | 1-5 below |

Every launcher exit was **0**, every AGY stdout parsed as JSON with `status: SUCCESS`,
every stderr was empty, every timeout was false, and every final job active count was **0**.
Sample counts were 360, 304, 322, 319, 294 respectively. The raw stdout sizes were
2099, 2099, 2099, 2099, 2098 bytes; those payloads are not reproduced here.

All five GUI parents had no console. Raw quota values, account information, window titles,
and absolute local paths are deliberately excluded from the committed evidence.

## Interpretation and limitations

1. In attempt 1, the window classes were `CASCADIA_HOSTING_WINDOW_CLASS` (process
   `WindowsTerminal`, PID 23188, detected at +1134 ms) and `PseudoConsoleWindow`
   (process `agy`, PID 27716, +1232 ms). **Do not count the pseudoconsole as a second
   human-visible terminal**: it is an internal console window, although `IsWindowVisible`
   reported true. The new Windows Terminal window is the relevant warning signal.
2. Visibility means the Win32 visible flag plus a SHOW event, not a screenshot or proof
   of pixels on screen. Occlusion, DWM cloaking, secure/other desktops and existing terminal
   tabs are not measured. Sub-sample flashes can be missed if their event arrives after
   destruction. The measured maximum polling gaps are reported, not claimed to be 10 ms.
3. Window capture is desktop-wide. Events are temporally associated, not formally traced
   to AGY's job; Windows Terminal can be activated through an external broker. No claims
   about every descendant's executable or command line are made. Lifetime job counts do
   not count processes started by an already-running external broker. Another worktree's
   verifier was active, so unrelated window activity cannot be excluded. This observation
   is a warning, **not conclusive causal proof that AGY created that Terminal window**.
4. This tests the requested **candidate launch shape**, not Aether's complete production
   runner. The disabled Windows `agy_usage::command()` still builds `cmd.exe /d /s /c
   "agy usage"`, without `--json`. The diagnostic instead launches the native EXE directly,
   uses file-backed output rather than pipes, and inherits the normal desktop/environment.
5. A short serial sample on one installed binary/session cannot establish a universal
   absence of windows. It does establish that this setup must not be declared safe just
   because later runs are quiet. No hook, quota poll, credential or global setting was changed.

## Reproduce deliberately (not an automatic test)

The target must already be installed and signed in. This invokes its own authenticated
quota command, not a model request. The self-test intentionally shows a form for 500 ms.
Use a **new** output directory for every run; existing evidence directories are refused.

```powershell
$scratch = Join-Path $env:TEMP ('aether-agy-gui-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $scratch | Out-Null
$exe = Join-Path $scratch 'agy-gui-probe.exe'
& "$env:WINDIR\Microsoft.NET\Framework64\v4.0.30319\csc.exe" /nologo /target:winexe /platform:x64 /reference:System.Windows.Forms.dll /reference:System.Web.Extensions.dll ("/out:$exe") (Join-Path $PWD 'scripts\diagnostics\agy-gui-probe.cs')
if ($LASTEXITCODE -ne 0) { throw 'Compilation failed' }
$out = Join-Path $scratch 'control'
$p = Start-Process $exe -ArgumentList @('--self-test', "`"$out`"") -WindowStyle Hidden -Wait -PassThru
if ($p.ExitCode -ne 0) { throw 'Positive control failed; do not interpret AGY results' }
$agy = (Get-Command agy.exe).Source
$out = Join-Path $scratch 'attempt-1'
$p = Start-Process $exe -ArgumentList @("`"$agy`"", "`"$out`"") -WindowStyle Hidden -Wait -PassThru
Get-Content (Join-Path $out 'result.json')
```

Inspect both the launcher exit and `result.json`: a zero launcher exit only means the
observation finished. The AGY exit, timeout, JSON status, window list and job counts are
separate fields. Errors go to `error.txt`. Private stdout/stderr must not be committed.
Remove only your own scratch directory after inspecting it and retaining sanitized evidence.

## Verification and rollback

- C# x64 GUI compile: passed; PE subsystem readback: `2`.
- Positive-control assertions: passed (exit 23, one window, two lifetime processes).
- Five result-file assertions: passed (no parent console, exit 0, JSON SUCCESS, no timeout,
  zero remaining job members). The window observation is deliberately not a safety PASS.
- `node scripts/verify.mjs quick`: exit 0. Both Rust crates type-checked; script tests
  124 passed, 0 failed, 3 skipped. This is exactly `.aether/project.json`'s quick command.
- FULL_VERIFICATION_PENDING
- `git diff --check` and unchanged `src-tauri` check: passed.

This is a standalone manual diagnostic and passive report, not a product behavior change;
the positive control replaces a conventional behavior RED/GREEN test. Rollback removes
only these two added files. RDD is `off (clone_local)` and was not changed.

## API references

- [Process creation flags](https://learn.microsoft.com/en-us/windows/win32/procthread/process-creation-flags):
  `CREATE_NO_WINDOW` controls the initial console process, not every future descendant.
- [Job accounting](https://learn.microsoft.com/en-us/windows/win32/api/winnt/ns-winnt-jobobject_basic_accounting_information):
  `TotalProcesses` includes terminated job members.
- [WinEvent hooks](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwineventhook):
  out-of-context delivery needs a message loop and is scoped to the current desktop.
