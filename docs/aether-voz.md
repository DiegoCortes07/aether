# Voz en AETHER para Windows

La voz es una entrada y salida opcional del chat de AETHER en Windows: la transcripción se envía como mensaje y la respuesta escrita puede leerse en voz alta. El modo inicial es `off`; el micrófono siempre inicia cerrado. La voz no cambia el proveedor que redacta la respuesta.

## Empezar con voz local

1. En el chat escribe `/voz` para ver el modo y los componentes detectados. El modo económico usa las voces integradas de Windows; actívalo con `/voz economico`.
2. Pulsa **F2** para hablar. Confirma que la indicación diga que escucha; pulsa **F2** para terminar/cerrar la escucha según el estado, o **Esc** para detener voz activa.
3. El texto reconocido aparece en el mismo chat. `/voz silencio` alterna la salida hablada sin impedir la transcripción; `/voz probar` reproduce «Hola, soy Aether. Si me oyes, la voz funciona.».

Para el modo avanzado local, instala los cuatro componentes indicados debajo y luego usa `/voz avanzado`. Si falta uno, `/voz` enumera qué falta. También se reconocen `economico`, `basico`, `windows`; `avanzado`, `local`, `whisper`; y `nube`, `gemini`, `google` (las tildes no son necesarias).

Si le hablas al [control del computador](aether-desktop.md#hablarle), el micrófono permanece abierto mientras te atiende, y «para», «espera» y «sigue» actúan al momento.

## Motores y componentes

| Modo | Reconocimiento y respuesta hablada | Requisitos y alcance |
|---|---|---|
| `/voz economico` | Motor de voz de Windows y entrada/salida del sistema | Local, pulsar para hablar; no instala modelos adicionales. |
| `/voz avanzado` | Whisper reconoce; Piper lee la respuesta | Local; requiere servidor, modelo Whisper, ejecutable Piper y voz Piper en el directorio de voz. Añade conversación continua opcional. |
| `/voz nube` | Gemini de Google procesa el audio y la respuesta | Requiere consentimiento escrito y `GEMINI_API_KEY`; el audio y el texto salen al servicio de Google. |
| `/voz off` | Apaga la voz | Predeterminado; no abre el micrófono. |

En Windows, la carpeta predeterminada es `%LOCALAPPDATA%\agent-radar\voice`; `AETHER_VOICE_DIR` la sustituye. Para el modo avanzado, coloca artefactos Windows compatibles bajo esta estructura (se aceptan subcarpetas de hasta tres niveles para los ejecutables):

```text
voice/
  whisper/**/whisper-server.exe
  piper/**/piper.exe
  models/ggml-<modelo>.bin
  models/<voz>.onnx
  models/<voz>.onnx.json
```

AETHER descubre esos archivos, pero no incluye un instalador/descargador de motores en esta guía. Usa artefactos de procedencia confiable que correspondan a Windows y revisa sus licencias y requisitos antes de colocarlos; no hay una versión ni proveedor de descarga fijado aquí. `settings.json` guarda preferencias como modo, conversación, silencio y consentimiento de nube; el permiso de escucha no se guarda.

## Conversación, activación y comandos

| Comando | Efecto y persistencia |
|---|---|
| `/voz conversar si` / `/voz conversar no` | Activa/desactiva escucha continua tras responder; solo en modo avanzado o nube. Preferencia persistente. |
| `/voz activacion si` / `/voz activacion no` | Habilita/deshabilita la palabra de activación «Hola, Aether» para esta sesión; no se guarda. Disponible en avanzado/nube. El micrófono permanece cerrado entre ejecuciones de la aplicación. |
| `/voz silencio` | Alterna la voz de salida y conserva el ajuste. |
| `/voz detener` | Detiene la escucha o reproducción activa. |
| `/voz probar` | Reproduce una frase de prueba para revisar la salida. |
| `/voz nube acepto` / `/voz nube retirar` | Consentimiento escrito y revocación de la ruta Gemini. No uses `/voz nube` para consentir: primero escribe explícitamente `acepto`. |

La palabra de activación y la conversación continua se limitan al modo avanzado/nube; no equivalen a una escucha perpetua entre sesiones de la aplicación. Pulsa **F2** para iniciar la escucha manual y **Esc** para parar el micrófono o la síntesis activa; si Esc no está atendiendo voz, conserva la función normal de la vista.

## Privacidad y confirmaciones

- La transcripción de voz llega al chat normal con su contexto; audio capturado vive en memoria y no se guarda como grabación.
- Los motores económico y avanzado son locales. En modo nube, tanto el audio como la respuesta pueden enviarse a Google Gemini; comprueba la clave y el consentimiento antes de activarlo. `/voz nube retirar` revoca el consentimiento y apaga el modo nube activo.
- La voz solo puede contestar **«no»** a una confirmación protegida. Para aprobar, usa el teclado y escribe **«sí»** en el control correspondiente. Una frase hablada nunca autoriza una acción.
- Las [preguntas de Aether](aether-tui.md#cuando-aether-te-pregunta) no se leen en voz alta. Si contestas hablando, tus palabras llegan como un mensaje normal y las preguntas se cierran.
- Si el reconocimiento o el dispositivo falla, el chat escrito sigue disponible; la voz no sustituye la selección explícita de acciones o permisos.

## Diagnóstico

1. Ejecuta `/voz` y sigue la lista exacta de archivos faltantes.
2. En modo económico, comprueba entrada/salida de audio y el acceso de micrófono de Windows; prueba con **F2** y luego `/voz probar`.
3. Para avanzado, confirma que `whisper-server.exe`, un `models/ggml-*.bin`, `piper.exe` y un par `models/*.onnx` más `*.onnx.json` se encuentren bajo el directorio reconocido.
4. Para nube, confirma que el consentimiento fue dado mediante `/voz nube acepto` y que `GEMINI_API_KEY` está configurada en el entorno que inicia AETHER. No pegues claves en el chat.

## Fuentes

- [Referencia de comandos](aether-tui-commands.md#apariencia-paneles-y-archivos)
- [Estado y detección de componentes](../src-tauri/src/voice.rs), [controles de teclado y consentimiento](../src-tauri/src/tui/chat/panel/voice.rs), [máquina de voz](../src-tauri/src/voice/machine.rs)

[Índice de documentación](README.md)
