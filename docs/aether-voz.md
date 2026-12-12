# Voz en Aether (Windows)

Habla con Aether en español y escucha sus respuestas, que también quedan escritas en el chat. La voz es solo otra forma de
escribir y leer: el motor de conversación es el mismo, y el reconocimiento (voz → texto) y la síntesis (texto → voz) son
piezas aparte que se pueden cambiar.

## Guía rápida

| Quiero… | Haz esto |
|---|---|
| Activar la voz | `/voz avanzado` (recomendado) o `/voz economico` |
| Hablar | Pulsa **F2**, habla y calla: se envía sola al detectar silencio. **F2** otra vez la envía antes. |
| Cancelar lo que estoy diciendo | **Esc** |
| Interrumpir la respuesta | **F2** (y hablas), o di «Aether, para» en modo avanzado |
| Callar la voz (solo texto) | `/voz silencio` (otra vez para volver a oírla) |
| Conversar sin pulsar F2 cada vez | `/voz conversar si` (modo avanzado) |
| Activar con «Hola, Aether» | `/voz activacion si` (modo avanzado, solo durante esta sesión) |
| Detener todo y cerrar el micrófono | **Esc**, `/voz detener` o di «deja de escuchar» |
| Cancelar lo que Aether está haciendo | Di «para» o «cancela» (como frase sola) |
| Ver el estado y qué falta | `/voz` |
| Probar la salida de audio | `/voz probar` |
| Desactivar la voz | `/voz off` |
| Usar Gemini (opcional, envía audio a Google) | `/voz nube acepto` y luego `/voz nube`; para retirar el permiso, `/voz nube retirar` |

Mientras la voz está activa, una línea con 🎙 muestra lo que hace: **● ESCUCHANDO** solo aparece con el micrófono abierto.

## Los modos

| | Económico | Avanzado (recomendado) | Nube (Gemini) |
|---|---|---|---|
| Reconocimiento | Dictado de Windows (`es-ES`, sin conexión) | Whisper large-v3-turbo en tu GPU (whisper.cpp + CUDA) | Gemini API |
| Voz | Voces de Windows (Helena es-ES, Sabina es-MX) | Piper `es_ES-davefx-medium` (neuronal, local) | Voz HD de Gemini |
| Calidad | Básica: confunde palabras; voz robótica | Alta: transcribe frases completas con puntuación; voz natural | La más natural (no probada aquí) |
| Latencia medida | ~0,45 s desde que acaba la frase hasta el texto | ~1,1 s hasta el texto (frase de 3 s); la voz empieza a sonar en ~1 s | Depende de la red (no medida) |
| Privacidad | Todo en el PC | Todo en el PC | El audio y el texto van a Google |
| Requisitos | Windows y su paquete de voz en español (ya instalado) | ~1,9 GB en `%LOCALAPPDATA%\agent-radar\voice`; GPU NVIDIA | Clave de AI Studio, facturación vinculada y `/voz nube acepto` |
| Coste adicional | 0 | 0 | Créditos de Google Cloud (10 USD/mes incluidos en Google AI Pro); por encima, pago por uso |
| Conversación continua, «Hola, Aether», interrumpir hablando | No (pulsar F2) | Sí | Sí |

**Para el día a día, usa el modo avanzado:** tiene la mejor calidad que se puede tener sin pagar y sin que el audio salga
del PC. El económico queda como reserva sin descargas: si falta algo del avanzado, Aether lo avisa y usa el de Windows.

## Qué ofrecen tus suscripciones (comprobado en documentación oficial, diciembre de 2026)

| Suscripción | Voz disponible | ¿Sirve para Aether? |
|---|---|---|
| Claude (Pro/Max) | Modo voz en las apps y dictado `/voice` en Claude Code (requiere sesión de claude.ai) | No: Anthropic no ofrece una API de audio; la voz es una función de sus apps |
| Codex / ChatGPT | Voz en la app de ChatGPT | Solo pagando aparte: la API de OpenAI (transcripción, voz, Realtime) se factura por separado de la suscripción |
| Google AI Pro | Gemini Live en la app; **10 USD/mes de créditos de Google Cloud** para la API de Gemini | Sí, con clave propia y facturación vinculada. Implementado pero apagado: no se usó ni se probó |
| OpenCode (Go/Zen) | Ninguna: su catálogo no trae modelos de voz | No |

Fuentes: help.openai.com (facturación de ChatGPT y de la API por separado), aistudio.google.com/docs/google-ai-plans
(créditos de Google AI Pro), code.claude.com/docs/en/voice-dictation y feature-availability (dictado ligado a claude.ai),
docs de OpenCode Go/Zen (sin modelos de voz). El nivel gratuito de la API de Gemini usa los datos para mejorar los
productos de Google; con facturación activa, no.

## Seguridad y privacidad

- El micrófono solo se abre cuando tú lo pides: **F2**, o la palabra de activación que tú encendiste en esta sesión. Al
  abrir Aether, nunca escucha.
- Mientras espera «Hola, Aether», el reconocimiento busca solo esa frase, en el PC; nada se transcribe ni se envía.
- **El audio no se guarda**: vive en memoria mientras se transcribe y se descarta. Solo queda el texto, como si lo
  hubieras escrito.
- **Por voz no se aprueba nada.** Un mensaje hablado entra como voz: a cualquier confirmación solo puedes contestar
  «no»; para aprobar, escribe «sí» con el teclado. Aether te lo recuerda en voz alta cuando te pide confirmar.
- Aether no se responde a sí mismo: no escucha mientras habla (salvo «Aether, para»), ignora una palabra de parada que
  esté en su propia respuesta y descarta lo que suene a su propia voz.
- Si algo falla (no hay micrófono, Windows lo bloquea, falta un componente), Aether lo dice en el chat y puedes seguir
  escribiendo.

## Problemas frecuentes

- **«Windows no deja usar el micrófono»**: Configuración → Privacidad y seguridad → Micrófono → activa «Permitir que las
  aplicaciones de escritorio accedan al micrófono».
- **«No hay micrófono»**: conecta uno y elígelo como predeterminado en Configuración → Sistema → Sonido → Entrada.
- **Falta el reconocimiento en español (modo económico)**: Configuración → Hora e idioma → Voz → añade Español (España).
- **Falta algo del modo avanzado**: `/voz` dice qué falta en `%LOCALAPPDATA%\agent-radar\voice` (ver abajo).

## Componentes del modo avanzado

En `%LOCALAPPDATA%\agent-radar\voice` (otra carpeta con `AETHER_VOICE_DIR`):

| Ruta | Qué es | Origen |
|---|---|---|
| `whisper\Release\whisper-server.exe` (+ DLL de CUDA) | whisper.cpp 1.9.6, compilación CUDA 12.4 | github.com/ggml-org/whisper.cpp, `whisper-bin-win-cuda-12.4.0-x64.zip` |
| `models\ggml-large-v3-turbo-q5_0.bin` | Modelo Whisper (574 MB) | huggingface.co/ggerganov/whisper.cpp |
| `piper\piper\piper.exe` | Piper 2023.11.14-2 | github.com/rhasspy/piper |
| `models\es_ES-davefx-medium.onnx` (+ `.onnx.json`) | Voz española, revisión `v1.0.0` (compatible con ese Piper) | huggingface.co/rhasspy/piper-voices |

Para quitar la voz por completo: `/voz off` y borra esa carpeta.

## Comprobado y pendiente

Comprobado en este PC (Ryzen 5 5600H, RTX 3050 Ti 4 GB, Windows 11), con audio de prueba sintetizado en lugar del
micrófono:

- Windows trae el reconocimiento `es-ES` sin conexión y las voces Helena y Sabina; hay un micrófono activo y Windows
  permite usarlo a las aplicaciones de escritorio.
- **Económico**: la frase «Buenos días, quiero abrir el proyecto de música» se reconoció entera en 0,45 s (confianza
  0,78), y la respuesta se leyó y se canceló bien.
- **Avanzado**: Whisper arranca en la GPU en ~1,5–2,6 s, una sola vez por sesión. Transcribió la misma frase con
  puntuación en 1,1 s (0,25–0,56 s de inferencia una vez cargado). Piper leyó dos frases y la reproducción terminó sin
  errores.
- Detecta «Hola, Éter» como palabra de activación, cancela la escucha sin enviar nada y, al apagar la voz, no deja
  procesos vivos. Para un cierre brusco de Aether, `whisper-server` va dentro de un *job object* de Windows que lo
  termina con Aether; ese caso concreto no se probó.
- Pruebas deterministas de la máquina de estados, del host, de los motores y del chat: cancelación, silencio, permiso
  denegado, falta de micrófono o de servicio, recuperación por texto, eco, interrupción y que un mensaje hablado nunca
  aprueba una acción protegida.

Pendiente (requiere que tú hables al PC):

1. **Micrófono real**: ninguna prueba automática abrió tu micrófono. Activa `/voz avanzado`, pulsa **F2**, di «¿Qué
   misiones tengo pendientes?» y calla: debe aparecer `🎙 ¿Qué misiones tengo pendientes?` y oírse la respuesta.
2. **Altavoces y eco real**: con altavoces (no auriculares), prueba `/voz conversar si` y comprueba que Aether no se
   contesta a sí mismo. Si pasa, usa auriculares o baja el volumen y avísalo.
3. **«Hola, Aether» en voz alta**: `/voz activacion si` y dilo a distancia normal. Whisper escribe a veces «Aether» de
   otra forma (en las pruebas, «Izar»); no afecta a la activación, que es local y fija, pero por eso las órdenes de voz
   funcionan mejor sin el nombre: «deja de escuchar», «para».
4. **Esc con una ventana de detalle abierta**: mientras la voz escucha o habla, el primer Esc es para la voz; el
   segundo cierra la ventana.
5. **Gemini**: implementado, pero sin probar contra la API real (no autorizaste usar la cuenta). Los nombres de modelo
   (`gemini-2.5-flash`, `gemini-2.5-flash-preview-tts`, voz `Kore`) pueden haber cambiado; habilitarlo requiere una
   clave de AI Studio en `GEMINI_API_KEY`, la facturación con tus créditos y `/voz nube acepto`.
