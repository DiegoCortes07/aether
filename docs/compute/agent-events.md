# Actividad durable del agente

El nodo conserva un registro local de transiciones tipadas del intento de un agente. No contiene texto de conversación, salida del proceso, rutas de sesión ni credenciales. `agent_status` conserva su contrato existente; la consulta de actividad es una operación v1 separada y no se anuncia en `hello.caps` para mantener la compatibilidad del cliente.

## Solicitud

Una consulta `agent_events` exige la identidad congelada completa y un cursor exclusivo:

```json
{"op":"agent_events","v":1,"rid":12,"run":"0123456789abcdef0123456789abcdef","attempt":1,"epoch":1,"spec_sha":"<64 lowercase hex>","after":0}
```

`after` es la última secuencia ya recibida. La respuesta exitosa tiene esta forma:

```json
{"rid":12,"ok":true,"result":{"run":"<run>","attempt":1,"epoch":1,"spec_sha":"<digest>","after":0,"events":[{"seq":1,"at_ms":1790000000000,"state":"accepted","reason":null,"exit_code":null}],"complete":true}}
```

Cada evento representa un estado guardado: `accepted`, `running`, `waiting`, `stopping`, `suspended` o `ended`. Una suspensión por cuota (`quota_checkpoint`) solo sigue a una espera con el mismo código de salida no nulo en un historial completo y no se puede volver a ejecutar ese intento. El evento no autoriza a recuperar un paquete ni acredita que el trabajo esté terminado. `reason` y `exit_code` son nulos cuando no aplican. `at_ms` es la hora Unix UTC en milisegundos capturada al observar la transición; no se inventan marcas de tiempo para estados históricos. Los eventos salen en orden creciente de `seq`; solo se devuelven secuencias mayores que `after`.

`complete` solo es verdadero cuando el sidecar íntegro conserva una historia continua desde el estado aceptado y su último evento coincide con el estado durable actual. Si falta o se daña el registro, o una escritura auxiliar falla, se devuelve una lista vacía/incompleta o una historia marcada incompleta; el nodo no reconstruye transiciones pasadas. Un cursor posterior a la última secuencia se rechaza.

El sidecar `events.json` está separado de `status.json`, ligado a run, intento, epoch y digest, limitado a 32 eventos y protegido por el mismo lock que las transiciones. Su escritura es best-effort: nunca impide guardar el estado autoritativo, iniciar el worker o cancelar. Una falla de actividad puede reducir la evidencia disponible, pero no cambia la decisión del supervisor.

## Leer desde el PC

- `/llevar actividad <id>` enseña únicamente el historial que ya está guardado en este PC. No consulta el agente.
- `/llevar actividad <id> actualizar` pide explícitamente los sucesos al nodo con la cuenta autorizada para el encargo. Solo lista los que no se habían recibido. Para ver los anteriores, usa la primera orden.
- La hora es UTC según el reloj del nodo. La secuencia, no el reloj del PC, indica el orden. Ante una pausa por cuota no se relanza el agente. Si falta historia el informe lo dice.
- El PC trae el prefijo completo y acotado para comparar los sucesos ya guardados antes de añadir otros. Una página acortada, alterada, de otro intento o con contenido imprevisto no sustituye las observaciones anteriores.
- El historial no es el recibo del trabajo ni autoriza recoger el resultado. Para conciliar el estado usa `/llevar actualizar <id>`, incluso si viste un evento de cierre. No repitas el lanzamiento.
