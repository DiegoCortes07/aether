# Watch a live test without leaving chat

Ask AETHER for a live test when seeing the interface would help. For example: **“Prueba la TUI aislada: espera a que aparezca, abre la ayuda, comprueba que se ve y vuelve al radar. Quiero verlo en vivo.”** AETHER proposes a target and numbered actions. Review the full plan before approving. Approval starts one background run, not an interactive shell.

| While a test runs | What happens |
| --- | --- |
| Type `/live` | Opens the read-only spectator next to or above chat; type it again to close. |
| Ask “¿Qué pasos pasaron y cuál falló?” | The assistant can consult the run summary. Screen contents are not sent to the model by the status tool. |
| Type `/live open` during or after a web run | Asks the OS to open that approved local page in your browser. The viewer does not start a server or drive the browser. |
| Type `/live close` | Hides the TUI panel without sending a key to the target or cancelling the test. Close an external browser tab using the browser itself. |

**Watching a different application.** If an agent is testing an app inside an Aether-hosted terminal, use `/agents` to find its exact `t-…` ID, then type `/live terminal t-…`. This reads the current visible screen; it does not attach a keyboard, resize the terminal, replay the transcript, or control the test. Chat stays yours. Hidden, protected or unobservable targets are refused. A private PTY inside an external agent cannot be reconstructed. For very fast isolated scenarios, open `/live` before requesting the test; the final results stay available after it ends.

**Terminal target.** This version launches a separate copy of the running Aether TUI in a real PTY. It uses the actual board renderer and navigation with sample sessions, without connecting to your production observer, agents, or credentials. You see a live text crop of its screen, not a video or a transcript of the agent. Tests can press allowed navigation keys and wait for expected text. A sent key is not a passed assertion. This is not yet a spectator for arbitrary terminal programs, nor does it test every production integration.

**Web target.** Start your development server first and supply the exact address, for example: **“Prueba http://127.0.0.1:5173/pedidos y comprueba si su respuesta contiene ‘Pedidos’. Déjame abrir la interfaz.”** Use a numeric loopback address, an explicit port, and a plain path without query or fragment. The runner checks text in the returned HTTP body, not a JavaScript-rendered DOM, a screenshot, CSS layout, or clicks. An SPA can render “Pedidos” in the browser even though its initial HTML does not contain it. The browser uses your normal browser profile; only the test runner itself refuses redirects.

**Reading the results.** The plan is bounded to 20 steps. The runner attempts them in the approved order, including after a failed assertion. If the target is unavailable, the affected steps are marked failed, not silently skipped. One run at a time is kept in the Aether process. A later approved run replaces the previous result. Closing the view is not the same as closing the Aether application.

The runner uses the same plan and terminal logic on Windows and Linux. The enclosing TUI must also have a working AETHER chat/provider on the platform; this feature does not install or port one.
