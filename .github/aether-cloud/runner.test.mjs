import test from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { assertCandidate, compose, matrixEnvironment, parseDispatch, validateProfile, validateRefName } from "./runner.mjs";

test("a single night delivery builds the actual source commit, not a new merge with an identical tree", () => {
  const base = "a".repeat(40), head = "b".repeat(40);
  const sources = [{ branch: `aether/night-${"1".repeat(32)}-111111`, sha: head }];
  const input = { base, target: "develop", sources };
  const contains = (ancestor, tip) => ancestor === base && tip === head;
  const merge = () => ({ head: "synthetic" });
  assert.deepEqual(compose(input, contains, merge), { head });
  assert.deepEqual(compose(input, () => false, merge), { head: "synthetic" });
  assert.deepEqual(compose({ ...input, sources: [{ branch: "ordinary", sha: head }] }, contains, merge), { head: "synthetic" });
});

const profile = {
  provider: "github-actions", repository: "DiegoCortes07/aether", control: "main",
  target: "develop", localPolicy: "git-only", main: "manual", fixer: "Dots",
  reviewer: "Duet", retries: 3,
  platforms: [{ id: "linux", runner: "ubuntu-22.04", test: [["node", "scripts/verify.mjs", "full"]],
    build: [["node", "scripts/verify.mjs", "release"]], artifacts: ["dist/aether"] }]
};
const sha = "a".repeat(40);

test("accepts a manual dispatch only when its control and protected default ref agree", () => {
  const dispatch = parseDispatch({
    eventName: "workflow_dispatch", ref: "refs/heads/main", refProtected: "true",
    defaultBranch: "main", repository: "DiegoCortes07/aether", control: sha,
    githubSha: sha, batch: "b".repeat(32), attempt: "0", base: sha,
    sources: JSON.stringify([{ branch: "feature/one", sha }]), revision: ""
  }, profile);
  assert.equal(dispatch.target, "develop");
  assert.equal(dispatch.sources.length, 1);
});

test("rejects non-manual, unprotected, wrong-control, and malformed dispatches", () => {
  const env = { eventName: "workflow_dispatch", ref: "refs/heads/main", refProtected: "true",
    defaultBranch: "main", repository: profile.repository, control: sha, githubSha: sha,
    batch: "b".repeat(32), attempt: "0", base: sha,
    sources: JSON.stringify([{ branch: "feature/one", sha }]), revision: "" };
  for (const changes of [
    { eventName: "push" }, { refProtected: "false" }, { ref: "refs/heads/other" },
    { control: "c".repeat(40) }, { batch: "B".repeat(32) }, { attempt: "-1" },
    { base: "" }, { sources: "[]" }, { sources: "not-json" },
    { sources: JSON.stringify([{ branch: "topic", sha: [sha] }]) },
    { sources: JSON.stringify([{ branch: "develop", sha }]) }
  ]) assert.throws(() => parseDispatch({ ...env, ...changes }, profile));
});

test("profile commands remain argv arrays and platform ids and refs are constrained", () => {
  assert.equal(validateProfile(profile), true);
  assert.equal(validateRefName("feature/a-1"), true);
  assert.equal(validateRefName("-option"), false);
  assert.equal(validateProfile({ ...profile, platforms: [{ ...profile.platforms[0], test: [["printf", ";"]] }] }), true);
  assert.throws(() => validateProfile({ ...profile, platforms: [{ ...profile.platforms[0], test: [["tool", "password=secret"]] }] }));
  assert.throws(() => validateProfile({ ...profile, platforms: [{ ...profile.platforms[0], id: "../linux" }] }));
  for (const item of [
    { id: ["linux"] }, { runner: ["ubuntu-latest"] }, { extra: "bad" }, { setup: null },
    { artifacts: ["dir\\file"] }, { artifacts: ["dir/a."] }, { test: [[" "]] }
  ]) assert.throws(() => validateProfile({ ...profile, platforms: [{ ...profile.platforms[0], ...item }] }));
  assert.throws(() => validateProfile({ ...profile, token: "not-a-credential" }));
});

test("configured commands do not inherit Actions write channels or login tokens", () => {
  const env = matrixEnvironment({
    PATH: "tools", GITHUB_SHA: sha, GITHUB_ENV: "env", GITHUB_PATH: "path", GITHUB_OUTPUT: "output",
    GITHUB_STEP_SUMMARY: "summary", GH_TOKEN: "fixture", GITHUB_TOKEN: "fixture", ACTIONS_RUNTIME_TOKEN: "fixture"
  });
  assert.deepEqual(env, { PATH: "tools", GITHUB_SHA: sha });
});

test("a resolved conflict is not replayed; a new base is reconciled on top", () => {
  const input = { base: sha, revision: "c".repeat(40), sources: [{ branch: "topic", sha: "b".repeat(40) }] };
  const noop = () => assert.fail("the corrected commit already contains this input");
  assert.deepEqual(compose(input, () => true, noop), { head: input.revision });
  const calls = [];
  const result = compose(input, (other) => other !== sha, (head, other) => {
    calls.push([head, other]);
    return { head: "d".repeat(40) };
  });
  assert.deepEqual(calls, [[input.revision, sha]]);
  assert.equal(result.head, "d".repeat(40));
});

test("a conflict keeps the last good parent and never reports success", () => {
  const input = { base: sha, sources: [{ branch: "a", sha: "b".repeat(40) }, { branch: "b", sha: "c".repeat(40) }] };
  const partial = "d".repeat(40);
  const result = compose(input, () => false, (head) => head === sha
    ? { head: partial } : { conflict: "conflicting paths" });
  assert.deepEqual(result, { head: partial, conflict: "conflicting paths" });
});

test("a stage that edits a tracked file or moves HEAD does not prove the candidate; new output does not matter", () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "aether-candidate-"));
  const git = (...args) => execFileSync("git", ["-C", root, "-c", "user.name=t", "-c", "user.email=t@example.invalid",
    "-c", "commit.gpgsign=false", ...args], { encoding: "utf8" }).trim();
  try {
    git("init", "-q");
    fs.writeFileSync(path.join(root, "source.txt"), "one\n");
    git("add", "source.txt");
    git("commit", "-q", "-m", "candidate");
    const head = git("rev-parse", "HEAD");
    fs.writeFileSync(path.join(root, "output.bin"), "built");
    assertCandidate(root, head);
    fs.writeFileSync(path.join(root, "source.txt"), "two\n");
    assert.throws(() => assertCandidate(root, head), /tracked candidate files/);
    git("commit", "-q", "-am", "moved");
    assert.throws(() => assertCandidate(root, head), /checkout changed/);
  } finally { fs.rmSync(root, { recursive: true, force: true }); }
});
