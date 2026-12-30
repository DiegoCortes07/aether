# Local Git package creation

`compute::pack::prepare` creates an offline Git pack for one exact, already-present committed SHA. It does not send the pack, update refs, stage files, or read the worktree as package input. The destination and transfer authorization remain the caller's responsibility.

The first package includes the commit's full reachable history. An incremental package is allowed only when the supplied full base SHA is present locally and is an ancestor of the exact tip. Both requests fail closed if the outgoing commit history cannot pass the existing push-safety inspection, is shallow or exceeds 1024 commits, contains sensitive paths/content, contains a Git LFS pointer, or cannot be inspected. Git submodules are rejected by that same history inspection. No remote, credential, hook, replacement ref, lazy object fetch, submodule, or LFS expansion is used.

Git is invoked without a shell through a fixed local operation. The pack is generated from the requested commit and optional negative base only, with deterministic single-threaded settings and no thin-pack dependency. The capture is binary-safe, time-bounded, and limited to 100 MiB; malformed, empty, incomplete, or oversized output is rejected. Its SHA-256 is computed over the exact returned bytes. A failed or interrupted capture returns no partial package. If required objects are not already local, callers must provision them through a separately authorized mechanism before packaging.

Tests use temporary local repositories and assert identical bytes for repeated packaging, full-history versus ancestor-excluding commit counts, refusal of unsafe history, and unchanged checkout state. They are authored here but are not run on the user's development PC under the repository's local-work policy; remote validation remains pending.

## What the inspection stops

Every outgoing commit is inspected, because history cannot be edited afterwards: a key that was added and then deleted still travels. A commit does not leave when it adds a sensitive path (`.env`, key and credential files), or when an added line or its message carries a credential: a service token, a three-part JWT, an address with its password, or a private key. The refusal names the commit, the file, the line and the rule, never the value.

Text about credentials is not a credential, so this passes:

- a private-key header quoted in code, a comment or a document, when nothing on that line or the sixteen below reads as key material; the names of types and functions do not. A header that takes its whole line is how a key file starts, so it only leaves as a sample: closed, with no key inside;
- in test code, a token or a password that is visibly made up: counts, alphabets, or words such as `fake` or `fixture`;
- a name that only starts like a token, such as a function called `npm_…`;
- in comments, documents and test code, an address with a placeholder password, or one for a name reserved for examples, such as `db.example.com` or `db.test`; a machine called just `test` may be a real one. For this PC the password has to be the user's own name or visibly made up, because a tunnel may end there.

A commit message is read like a document.

A private key is also recognized by its first bytes, in the forms OpenSSL, OpenSSH and OpenPGP write it, locked with a password or not. So it is stopped without its header too: when that is in another file, or in an earlier or later commit. JSON may escape its slashes or its plus signs. Nobody reads the bytes of a binary file, so there the match alone decides, and an OpenPGP key is only recognized by its header: a picture inside a PDF may start like one by chance.

A test applies these rules to every tracked file of this repository, so text that would stop a send is noticed before it reaches the history. Write such fixtures in pieces, with `concat!` or `format!`.

No outgoing commit may hold a Git LFS pointer either, whether it adds it or only inherits it. The trees are read one by one only when an outgoing commit adds the line of a pointer, or when a commit already there, where what leaves begins, holds one.

## Transfer

The [separate transfer command](equipos.md#enviar-código-sin-publicar-ramas) regenerates this package after consent and checks its digest, length and commit count before contacting a pinned account. The node must opt into [isolated imports](incoming.md); no build or agent starts as a consequence of receipt.

## Receiving on Linux

A bounded upload does not bound the size of an expanded working tree. During
preparation the node isolates only the approved commit and its reachable
history (for an incremental import, only the declared base is taken from
the mirror). Before writing worktree files it checks the raw tree listing:
regular blobs only, at most 64 MiB each, 512 MiB across paths, one million
entries and at most 128 nested directories. A repeated blob counts once for
each path. Exceeding a limit prevents checkout; it does not authorize a
different commit or a retry on the PC.
