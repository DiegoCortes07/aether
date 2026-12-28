# Preparar los binarios para un piloto de Linux

Este paso opcional se ejecuta **solo en la máquina externa de validación autorizada**. Prepara una copia aislada para el piloto de Linux. No instala, publica, activa ni cambia el flujo de release. No usa red ni ejecuta los binarios.

## Requisitos

- Linux x64, Node.js 24 y `/usr/bin/objdump`. Usa una carpeta privada, sin otros escritores y con soporte para enlaces físicos.
- Proveer una carpeta absoluta con exactamente seis archivos regulares, sin enlaces: los cinco binarios Linux de `scripts/npm-stage.mjs` y `aether-node`.
- Cada archivo puede medir como máximo 128 MiB y el total, 256 MiB.
- Los cinco productos de Aether deben ser ELF64 little-endian x86-64 ejecutables/PIE. `aether-node` también debe cumplir esa comprobación. Todos deben tener evidencia de símbolos GLIBC compatible con el máximo 2.35.
- Elegir una ruta absoluta de salida que todavía no exista y que esté fuera del repositorio y de la carpeta de entrada. No reutilizar una salida parcial.

## Preparación

En la misma revisión validada, `node scripts/verify.mjs release` genera los cinco productos habituales. Para este piloto, compila el supervisor por separado con `cargo build --locked --release --manifest-path crates/aether-node/Cargo.toml --bin aether-node`. Reúne copias de los seis ejecutables de esa revisión en la carpeta de entrada. No uses un binario instalado ni uno de otra rama. Una arquitectura y una ABI compatibles no demuestran el origen de un archivo.

```sh
node scripts/compute-node-stage.mjs \
  --bin-dir /ruta/absoluta/binarios \
  --out /ruta/absoluta/nueva-salida
```

El comando rechaza argumentos adicionales, rutas relativas, enlaces, archivos inesperados, cambios de bytes, formatos o ABI desconocidos, y destinos existentes. Comprueba los productos con el inspector de Compute y el `objdump` fijo del sistema; nunca los inicia. El proceso usa `scripts/npm-stage.mjs` y su `TARGETS` en una raíz nueva con solo los manifiestos y archivos auxiliares necesarios.

## Resultado

- `linux-bin/`: copias de los seis binarios y `SHA256SUMS.txt`.
- `npm-stage/npm/aether-linux-x64/`: paquete Linux preparado, con los seis binarios, sumas y una lista `files` que incluye explícitamente `bin/aether-node` y `bin/SHA256SUMS.txt`.
- `COMPLETE.txt`: se escribe al final únicamente después de verificar ambas carpetas, los seis hashes y el modo `0755` de cada producto.

Si falla una comprobación, puede quedar una carpeta parcial, pero nunca tendrá `COMPLETE.txt`; consérvala para inspección y elige otra ruta nueva para un intento posterior. El marcador prueba solo esta preparación local: no autoriza copiarla a un equipo, instalar npm, cambiar los valores predeterminados, desplegar o publicar. Esas acciones requieren su propio permiso y validación externa.
