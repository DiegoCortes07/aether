import fs from "node:fs";
import { randomUUID } from "node:crypto";
import path from "node:path";
import { spawnSync } from "node:child_process";

const SHA = /^(?!0{40}$)[a-f0-9]{40}$/;
const BATCH = /^[a-f0-9]{32}$/;
const ID = /^[a-z0-9-]{1,32}$/;
const PREFIX = "aether-cloud/";
const fail = (message) => { throw new Error(message); };

export function validateRefName(name) {
  return typeof name === "string" && name.length > 0 && name.length <= 180
    && !name.startsWith("-") && !name.includes("..") && !name.endsWith(".")
    && !name.toLowerCase().startsWith(PREFIX)
    && name.split("/").every((part) => part && !part.startsWith(".") && !part.endsWith(".lock")
      && /^[A-Za-z0-9_.-]+$/.test(part));
}

function validCommands(commands, required) {
  return Array.isArray(commands) && (!required || commands.length > 0) && commands.length <= 32
    && commands.every((argv) => Array.isArray(argv) && argv.length > 0 && argv.length <= 64
      && typeof argv[0] === "string" && argv[0].trim().length > 0
      && argv.every((arg) => typeof arg === "string" && arg.length <= 2048 && !/[\x00-\x1f\x7f]/.test(arg)
        && !/^(?:token|password|secret|authorization|api[_-]?key)=/i.test(arg)));
}

export function validateProfile(profile) {
  const keys = ["provider", "repository", "control", "target", "localPolicy", "main", "fixer", "reviewer", "retries", "platforms"];
  if (!profile || Object.keys(profile).some((k) => !keys.includes(k))
    || profile.provider !== "github-actions" || typeof profile.repository !== "string"
    || !/^[A-Za-z0-9_.-]+\/[A-Za-z0-9_.-]+$/.test(profile.repository)
    || !validateRefName(profile.control) || !validateRefName(profile.target)
    || ["main", "master", profile.control.toLowerCase()].includes(profile.target.toLowerCase())
    || !["git-only", "standard"].includes(profile.localPolicy) || profile.main !== "manual"
    || !Number.isInteger(profile.retries) || profile.retries < 0 || profile.retries > 10
    || typeof profile.fixer !== "string" || typeof profile.reviewer !== "string"
    || profile.fixer.trim() !== profile.fixer || profile.reviewer.trim() !== profile.reviewer
    || profile.fixer.toLowerCase() === profile.reviewer.toLowerCase() || !/^[\p{L}\p{N} ._-]{1,60}$/u.test(profile.fixer)
    || !/^[\p{L}\p{N} ._-]{1,60}$/u.test(profile.reviewer)
    || !Array.isArray(profile.platforms) || profile.platforms.length < 1 || profile.platforms.length > 12) fail("Invalid trusted .aether/cloud.json profile.");
  const ids = new Set();
  for (const platform of profile.platforms) {
    if (!platform || Object.keys(platform).some((k) => !["id", "runner", "setup", "test", "build", "artifacts"].includes(k))
      || typeof platform.id !== "string" || !ID.test(platform.id) || ids.has(platform.id)
      || typeof platform.runner !== "string" || !/^(?:windows|ubuntu|macos)-(?:latest|[0-9.]{1,8})$/.test(platform.runner)
      || !validCommands(platform.setup === undefined ? [] : platform.setup, false) || !validCommands(platform.test, true)
      || !validCommands(platform.build, true) || (platform.artifacts !== undefined && !Array.isArray(platform.artifacts))
      || (platform.artifacts ?? []).length > 64
      || !(platform.artifacts ?? []).every((item) => typeof item === "string" && item.length <= 256
        && item.split("/").every((part) => part && !part.startsWith(".") && !/[. ]$/.test(part)
          && /^[A-Za-z0-9 ._-]+$/.test(part)))) fail("Invalid trusted .aether/cloud.json platform.");
    ids.add(platform.id);
  }
  return true;
}

export function parseDispatch(env, profile) {
  validateProfile(profile);
  if (env.eventName !== "workflow_dispatch" || env.refProtected !== "true"
    || env.ref !== `refs/heads/${profile.control}` || env.defaultBranch !== profile.control
    || env.repository?.toLowerCase() !== profile.repository.toLowerCase() || !SHA.test(env.control ?? "") || env.control !== env.githubSha
    || !BATCH.test(env.batch ?? "") || !/^(?:0|[1-9][0-9]*)$/.test(env.attempt ?? "")
    || !SHA.test(env.base ?? "")) fail("Dispatch must run from the protected default control revision with valid batch, attempt, and base inputs.");
  let sources;
  try { sources = JSON.parse(env.sources); } catch { fail("Sources must be a JSON array of exact published branch tips."); }
  if (!Array.isArray(sources) || sources.length < 1 || sources.length > 10) fail("Provide 1 to 10 exact source branch tips.");
  const branches = new Set();
  for (const source of sources) {
    if (!source || Object.keys(source).some((key) => !["branch", "sha"].includes(key))
      || !validateRefName(source.branch) || typeof source.sha !== "string" || !SHA.test(source.sha) || branches.has(source.branch.toLowerCase())
      || source.branch.toLowerCase() === profile.target.toLowerCase()
      || ["main", "master", profile.control.toLowerCase()].includes(source.branch.toLowerCase())) fail("A source branch or SHA is invalid or protected.");
    branches.add(source.branch.toLowerCase());
  }
  if (env.revision && !SHA.test(env.revision)) fail("Revision must be empty or a full lowercase commit SHA.");
  return { batch: env.batch, attempt: env.attempt, base: env.base, sources, revision: env.revision || "", target: profile.target };
}

function command(program, args, options = {}) {
  const result = spawnSync(program, args, { encoding: "utf8", stdio: ["ignore", "pipe", "pipe"], ...options });
  if (result.error) fail(`${program} could not start: ${result.error.message}`);
  if (result.status !== 0) fail(`${program} ${args[0] ?? ""} failed (${result.status}): ${(result.stderr || result.stdout).slice(-4000)}`);
  return (result.stdout || "").trim();
}

function trustedInputs() {
  const profilePath = path.resolve(import.meta.dirname, "..", "..", ".aether", "cloud.json");
  const profile = JSON.parse(fs.readFileSync(profilePath, "utf8").replace(/^\uFEFF/, ""));
  const env = {
    eventName: process.env.GITHUB_EVENT_NAME, ref: process.env.GITHUB_REF,
    refProtected: process.env.GITHUB_REF_PROTECTED, defaultBranch: process.env.DEFAULT_BRANCH,
    repository: process.env.GITHUB_REPOSITORY, control: process.env.INPUT_CONTROL,
    githubSha: process.env.GITHUB_SHA, batch: process.env.INPUT_BATCH,
    attempt: process.env.INPUT_ATTEMPT,
    base: process.env.INPUT_BASE, sources: process.env.INPUT_SOURCES, revision: process.env.INPUT_REVISION
  };
  return { profile, dispatch: parseDispatch(env, profile) };
}

function git(args, options) { return command("git", args, options); }
function authenticatedGit(args) {
  const { GITHUB_TOKEN: token, ...env } = process.env;
  if (!token) fail("Prepare requires the GitHub job token.");
  // No token in the command line, checked-in configuration or error output.
  const result = spawnSync("git", args, {
    stdio: "ignore",
    env: { ...env, GIT_TERMINAL_PROMPT: "0", GIT_CONFIG_COUNT: "1", GIT_CONFIG_KEY_0: "http.extraheader",
      GIT_CONFIG_VALUE_0: "AUTHORIZATION: basic " + Buffer.from("x-access-token:" + token).toString("base64") }
  });
  if (result.error || result.status !== 0) fail("Git " + args[0] + " failed; check permissions and ref freshness.");
}
function writeOutput(values) {
  const rows = Object.entries(values).map(([key, value]) => `${key}=${value}`).join("\n") + "\n";
  fs.appendFileSync(process.env.GITHUB_OUTPUT, rows, { encoding: "utf8" });
}

function mergeTree(left, right) {
  const result = spawnSync("git", ["merge-tree", "--write-tree", left, right], { encoding: "utf8" });
  if (result.error) fail(`git merge-tree unavailable: ${result.error.message}`);
  if (result.status !== 0 && result.status !== 1) fail("Could not compute the merge tree.");
  if (result.status === 1) return { conflict: true, details: (result.stdout + result.stderr).slice(-12000) };
  const tree = result.stdout.split(/\r?\n/, 1)[0];
  if (!SHA.test(tree)) fail("git merge-tree returned no valid tree.");
  return { tree };
}

function commitTree(tree, parents, message) {
  const args = ["commit-tree", tree];
  for (const parent of parents) args.push("-p", parent);
  args.push("-m", message);
  return git(args, { env: { ...process.env, GIT_AUTHOR_NAME: "Aether Cloud", GIT_AUTHOR_EMAIL: "aether-cloud@users.noreply.github.com",
    GIT_COMMITTER_NAME: "Aether Cloud", GIT_COMMITTER_EMAIL: "aether-cloud@users.noreply.github.com" } });
}

function isAncestor(ancestor, descendant) {
  const result = spawnSync("git", ["merge-base", "--is-ancestor", ancestor, descendant], { stdio: "ignore" });
  if (result.error) fail(`git merge-base unavailable: ${result.error.message}`);
  if (result.status === 0) return true;
  if (result.status === 1) return false;
  fail(`git merge-base failed (${result.status}).`);
}

// Start from a correction if supplied: trying the original conflicting merge first
// would reject every correction, even a descendant of all the requested commits.
export function compose(input, contains, merge) {
  // A workbench receipt belongs to the exact source SHA. Only fast-forward
  // a single fresh reservation which already contains the whole pinned base.
  const [source] = input.sources;
  if (!input.revision && input.sources.length === 1 && /^aether\/night-[0-9a-f]{32}-[0-9a-f]{6}$/.test(source.branch)
      && contains(input.base, source.sha)) return { head: source.sha };
  let head = input.revision || input.base;
  const parents = [{ branch: input.target, sha: input.base }, ...input.sources];
  for (const parent of parents) {
    if (head === parent.sha || contains(parent.sha, head)) continue;
    const result = merge(head, parent.sha, parent.branch);
    if (result.conflict !== undefined) return { head, conflict: result.conflict };
    head = result.head;
  }
  return { head };
}

async function prepare() {
  const { profile, dispatch } = trustedInputs();
  const repo = process.env.GITHUB_REPOSITORY;
  const api = process.env.GITHUB_API_URL;
  const token = process.env.GITHUB_TOKEN;
  const headers = { authorization: `Bearer ${token}`, accept: "application/vnd.github+json", "x-github-api-version": "2022-11-28" };
  const getRef = async (branch) => {
    const response = await fetch(`${api}/repos/${repo}/git/ref/heads/${encodeURIComponent(branch)}`, { headers });
    if (!response.ok) fail(`Published branch ref unavailable: ${branch} (${response.status}).`);
    return (await response.json()).object?.sha;
  };
  const remoteBase = await getRef(profile.target);
  if (remoteBase !== dispatch.base) fail("The target base SHA is stale; refresh the batch before dispatch.");
  for (const source of dispatch.sources) if (await getRef(source.branch) !== source.sha) fail(`Source branch tip changed: ${source.branch}.`);
  const candidateRef = `${PREFIX}${dispatch.batch}`;
  const existing = await fetch(`${api}/repos/${repo}/git/ref/heads/${encodeURIComponent(candidateRef)}`, { headers });
  if (!existing.ok && existing.status !== 404) fail("Cannot inspect the temporary branch.");
  const existingSha = existing.ok ? (await existing.json()).object?.sha : "";
  if (dispatch.revision && existingSha !== dispatch.revision) fail("The supplied correction revision is not the current temporary candidate tip.");
  if (!dispatch.revision && existingSha) fail("Batch ref already exists; provide its exact current revision for reconciliation.");

  // A full control checkout includes branch histories; fetch protected inputs again and
  // check the fetched object, not a mutable name or a branch with the same short name.
  const fetchTip = (branch, expected) => {
    authenticatedGit(["fetch", "--no-tags", "origin", "refs/heads/" + branch]);
    if (git(["rev-parse", "FETCH_HEAD"]) !== expected) fail("Branch moved while fetching: " + branch);
  };
  fetchTip(profile.target, dispatch.base);
  for (const source of dispatch.sources) fetchTip(source.branch, source.sha);
  if (dispatch.revision) fetchTip(candidateRef, dispatch.revision);

  const { head, conflict } = compose(dispatch, isAncestor, (left, right, name) => {
    const merged = mergeTree(left, right);
    return merged.conflict ? { conflict: merged.details } : {
      head: commitTree(merged.tree, [left, right], "Aether Cloud " + dispatch.batch + ": merge " + name)
    };
  });
  authenticatedGit(["push", "origin", head + ":refs/heads/" + candidateRef]);
  if (conflict !== undefined) {
    // Do not process workflow commands from untrusted file names.
    const marker = randomUUID();
    console.log("::stop-commands::" + marker);
    console.error("Merge conflict on " + candidateRef + ". Resolve there, preserve all parents, and submit the new SHA.\n" + conflict);
    console.log("::" + marker + "::");
    process.exitCode = 1;
    return;
  }
  const matrix = JSON.stringify(profile.platforms.map(({ id, runner, artifacts }) => ({
    id, runner, artifacts: Boolean(artifacts?.length)
  })));
  writeOutput({ candidate: head, matrix });
  console.log(`Prepared ${candidateRef} at ${head}; target ${profile.target} was not changed.`);
}

function loadPlatform() {
  const profile = JSON.parse(fs.readFileSync(path.resolve(import.meta.dirname, "..", "..", ".aether", "cloud.json"), "utf8").replace(/^\uFEFF/, ""));
  validateProfile(profile);
  const platform = profile.platforms.find((item) => item.id === process.env.PLATFORM_ID);
  if (!platform) fail("Matrix platform does not exist in the trusted profile.");
  return platform;
}

export function matrixEnvironment(input) {
  const env = { ...input };
  for (const key of ["GITHUB_TOKEN", "GH_TOKEN", "ACTIONS_RUNTIME_TOKEN", "GITHUB_ENV", "GITHUB_OUTPUT",
    "GITHUB_PATH", "GITHUB_STEP_SUMMARY", "GITHUB_STATE"]) delete env[key];
  // In particular keep Windows tests out of AppData, like this project's normal CI.
  if (env.RUNNER_TEMP) env.TEMP = env.TMP = env.TMPDIR = env.RUNNER_TEMP;
  return env;
}

function runCommands(commands) {
  for (const argv of commands) {
    let program = argv[0];
    let args = argv.slice(1);
    if (process.platform === "win32" && program === "npm") {
      const cli = process.env.PATH.split(path.delimiter)
        .map((folder) => path.join(folder, "node_modules", "npm", "bin", "npm-cli.js"))
        .find((candidate) => fs.existsSync(candidate));
      if (!cli) fail("Node.js 24 was set up, but its npm CLI was not found on PATH.");
      program = process.execPath;
      args = [cli, ...args];
    }
    const marker = randomUUID();
    console.log("::stop-commands::" + marker);
    const result = spawnSync(program, args, {
      cwd: process.env.CANDIDATE_DIR, stdio: "inherit", shell: false, env: matrixEnvironment(process.env)
    });
    console.log("\n::" + marker + "::");
    if (result.error || result.status !== 0) fail(`Configured command failed: ${argv[0]} (${result.status ?? result.error?.message}).`);
  }
}

// A command may write ignored or untracked output, never the sources that are being proved.
export function assertCandidate(root, sha) {
  if (git(["-C", root, "rev-parse", "HEAD"]) !== sha) fail("Candidate checkout changed.");
  if (git(["-C", root, "status", "--porcelain", "--untracked-files=no"])) {
    fail("A configured command changed tracked candidate files. Nothing here proves the candidate commit.");
  }
}

function runMatrix(stage) {
  const platform = loadPlatform();
  const root = fs.realpathSync(process.env.CANDIDATE_DIR);
  assertCandidate(root, process.env.CANDIDATE_SHA);
  if (stage === "setup") runCommands(platform.setup ?? []);
  else if (stage === "test") runCommands(platform.test);
  else if (stage === "build") runCommands(platform.build);
  else if (stage === "artifacts") {
    const staging = path.join(process.env.RUNNER_TEMP, "aether-artifacts");
    fs.mkdirSync(staging);
    for (const item of platform.artifacts ?? []) {
      const source = path.resolve(root, item);
      const info = fs.lstatSync(source);
      if (!info.isFile() || info.size === 0 || fs.realpathSync(source) !== source) {
        fail("Expected a regular file inside the candidate checkout: " + item);
      }
      const destination = path.join(staging, item);
      fs.mkdirSync(path.dirname(destination), { recursive: true });
      fs.copyFileSync(source, destination, fs.constants.COPYFILE_EXCL);
    }
  } else fail("Unknown matrix stage.");
  assertCandidate(root, process.env.CANDIDATE_SHA);
}

if (import.meta.main) {
  try {
    if (process.argv[2] === "prepare") await prepare();
    else if (process.argv[2] === "matrix") runMatrix(process.argv[3]);
    else fail("Use prepare or matrix.");
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
