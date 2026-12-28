# Destinos de compilación

`/compilar destinos` (equivale a `/compilar destinos full`) y `/compilar destinos release` muestran evidencia local para ayudar a elegir un equipo Linux del proyecto. Son consultas de solo lectura: no sondean, reservan, crean una propuesta ni inician un trabajo, y nunca seleccionan el PC como sustituto.

## Qué compara

- Solo cuenta un equipo activo cuyo sondeo fijado confirme Linux x64, systemd persistente, al menos 14 GiB de memoria, las herramientas de compilación y el rol `build`.
- El permiso del proyecto debe existir localmente y el sondeo fijado debe incluir ese mismo ID de proyecto. Identidad o confianza ausentes se excluyen.
- Si figura como VM de Google, debe tener una [revisión manual vinculada](manual-setup.md#google-fijar-un-límite-antes-de-enviar-trabajo) que declare la VM en marcha y cubra todo el plazo. La recomendación no crea una revisión ni comprueba el proveedor.
- Un trabajo pesado pendiente, en curso o de resultado incierto mantiene ocupado el destino, aunque se consulte con otro alias de la misma máquina. La consulta no reintenta ni resuelve ese estado.
- Entre equipos elegibles, el último éxito comparable entre los 100 más recientes de los últimos 90 días se compara solo si coincide el proyecto, receta y cuenta SSH fijada del ejecutor. La duración debe venir de un recibo exitoso ligado al ID, época, intento y hash exactos; solo se acepta `active_secs` entre 1 y 9000. No se infiere tiempo de espera por SSH. Los medidos se ordenan por duración; los demás quedan después, por alias. Sin evidencia comparable, la salida dice «sin historial».
- La lista explica exclusiones conocidas y oculta la cuenta SSH, el host, la ruta de identidad y la huella.

La lista es orientación, no una decisión de colocación. Elige explícitamente un alias en `/compilar full <SHA completo> en <alias>` o `/compilar release <SHA completo> en <alias>`. Un commit no publicado no se ofrece a Actions; `full` muestra GitHub Actions solo como alternativa explícita para un SHA publicado. Esta vista no valida ni ejecuta esa alternativa.

Los datos de recursos vienen del último sondeo fijado; la RAM indicada es la memoria total sondeada, no una lectura de memoria libre. No se consultan proveedores, precios ni créditos.

## Esperar por capacidad ocupada

Se conserva la identidad aprobada del intento, no la que tenga el alias hoy. Cambiar la huella o la función no libera la reserva del alias. Dos alias con la misma huella o el mismo host y puerto comparten capacidad para compilaciones, y una misma cuenta no puede ocupar dos plazas cambiando de función. La cuenta separada de agentes no consume por sí sola la plaza de compilación. Si el destino se perdió, revisa [el intento original](lost-contact.md).

Si el trabajo pendiente pertenece al mismo proyecto y su registro local es válido, `/compilar destinos` y la tarjeta de la propuesta muestran su ID y `/compilar actualizar <id>`. Un bloqueo de otro proyecto o con datos dudosos solo aparece como ocupado, sin ID ni detalles. Ninguna vista reserva una plaza ni pone trabajos en cola.

Después de resolver el bloqueo, vuelve a consultar destinos y confirma únicamente si la propuesta todavía está vigente; si no, crea otra. Si el nodo rechaza una propuesta por estar ocupado, no repitas esa confirmación: comprueba destinos y el estado conocido, y solo después prepara una propuesta local nueva. El rechazo no demuestra que el nodo esté libre.
