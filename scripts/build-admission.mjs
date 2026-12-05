import fs from 'node:fs';
import path from 'node:path';
import { randomUUID } from 'node:crypto';
import { spawn } from 'node:child_process';
import { isMainThread } from 'node:worker_threads';

// Shared with Rust on a local filesystem. Drain pre-v2 users before upgrading:
// they do not take this gate and can still unlink a replacement slot.
const registrationPattern = /^([1-9][0-9]*)-[!-~]+$/;
const ticketPattern = /^t-([0-9]+)$/;

const retryBuffer = new Int32Array(new SharedArrayBuffer(4));
const sharingErrors = new Set(['EPERM', 'EACCES', 'EBUSY']);

function readTicket(registration) {
  for (let attempt = 0; ; attempt += 1) {
    try {
      const entries = fs.readdirSync(registration);
      for (const entry of entries) {
        const match = ticketPattern.exec(entry);
        if (match) return BigInt(match[1]);
      }
      return null; // Still choosing.
    } catch (err) {
      if (err?.code === 'ENOENT' || err?.code === 'ENOTDIR') return undefined; // Gone.
      // Windows can briefly deny enumeration during directory removal. An
      // unreadable peer is neither gone nor choosing: retry or fail closed.
      if (attempt === 4 || !sharingErrors.has(err?.code)) throw err;
      Atomics.wait(retryBuffer, 0, 0, 5 * (attempt + 1));
    }
  }
}

function armWorkerCleanup(own) {
  // Worker.terminate() can bypass finally while the shared PID remains live.
  // Give a separate process only this private path and a worker-owned pipe.
  // It may remove the path after EOF, never on a timeout or a pipe error.
  const child = spawn(process.execPath, ['--input-type=module', '-e', `
    import fs from 'node:fs';
    process.stdin.on('end', () => {
      fs.rmSync(process.argv[1], { recursive: true, force: true, maxRetries: 3 });
    });
    process.stdin.resume();
  `, '--', path.resolve(own)], {
    env: {},
    stdio: ['pipe', 'ignore', 'ignore'],
    windowsHide: true,
  });
  // A failed spawn must not publish. Errors after spawn leave the live-PID
  // registration fail-closed; the helper never changes the owner's liveness.
  child.on('error', () => {});
  child.stdin.on('error', () => {});
  if (!child.pid) {
    child.stdin.destroy();
    throw new Error('Could not start build admission cleanup');
  }
  return () => child.stdin.destroy();
}

// One session per acquisition, not per poll. The ID belongs to this invocation
// alone; it can enter the bakery again only after retiring its previous ticket.
export function withBuildAdmission(dir, isPidAlive, wait, use) {
  const gate = path.join(dir, '.admission-v2');
  fs.mkdirSync(gate, { recursive: true });
  const id = `${process.pid}-${randomUUID()}`;
  const own = path.join(gate, id);
  if (!isMainThread && fs.lstatSync(own, { throwIfNoEntry: false })) {
    throw new Error('Build admission registration already exists');
  }
  const closeCleanup = isMainThread ? null : armWorkerCleanup(own);
  const remove = (registration) => fs.rmSync(registration, { recursive: true, force: true, maxRetries: 3 });
  function *peers() {
    const ids = fs.readdirSync(gate);
    for (const peerId of ids) {
      const match = registrationPattern.exec(peerId);
      if (peerId !== id && match && peerId === peerId.toLowerCase()) {
        yield [peerId, Number(match[1]), path.join(gate, peerId)];
      }
    }
  }
  function liveTicket(pid, registration) {
    if (isPidAlive(pid)) return readTicket(registration);
    // Best effort: the unique dead registration does not need to be removed to make progress.
    try { remove(registration); } catch {}
    return undefined;
  }

  function attempt(claim, rollback) {
    // Lamport bakery doorway: publish with atomic mkdir and snapshot IDs before
    // reading tickets so enumeration never follows a live iterator.
    fs.mkdirSync(own);
    let result = null;
    try {
      let max = 0n;
      for (const [, pid, registration] of peers()) {
        const ticket = liveTicket(pid, registration);
        if (typeof ticket === 'bigint' && ticket > max) max = ticket;
      }
      const ownTicket = max + 1n;
      fs.mkdirSync(path.join(own, `t-${ownTicket}`));

      // Registrations that start after this snapshot see our published ticket.
      for (const [peerId, pid, registration] of peers()) {
        while (true) {
          const ticket = liveTicket(pid, registration);
          // IDs are ASCII, so JS string ordering is the wire's ASCII ordering.
          if (ticket === undefined || (ticket !== null && (ticket > ownTicket || (ticket === ownTicket && peerId > id)))) break;
          wait();
        }
      }
      result = claim();
      return result;
    } finally {
      try {
        remove(own);
      } catch (retireError) {
        // No guard was handed out. Even if retirement partially succeeded, a
        // live initialized slot still belongs to this claimant until release.
        if (result !== null) {
          try { rollback(result); } catch (rollbackError) {
            throw new AggregateError([retireError, rollbackError], 'Could not retire admission or roll back its slot');
          }
        }
        throw retireError;
      }
    }
  }

  try {
    return use(attempt);
  } finally {
    closeCleanup?.();
  }
}
