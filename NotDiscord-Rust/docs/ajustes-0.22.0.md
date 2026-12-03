# NotDiscord 0.22.0 · Escala, fotos en el historial y stickers

3 de diciembre de 2026 · NotDiscord estándar para Windows x64 · [Descargar](https://github.com/SlimoDev/RustyCord/releases/tag/NotDiscord-v0.22.0) · [Acta de publicación](../evidence/publication-0.22.0.json)

Esta actualización mediana amplía el selector de stickers y corrige el arrastre de la escala y la posición de las fotos. [El análisis de tiempos de carga](#siguiente-versión--tiempos-de-carga) queda para la próxima entrega.

## Ajustes de interfaz

**Simplificado y Discord conservan la misma escala.** Ambos muestran los avatares del chat a 40 puntos y los nombres de los autores a 16 en el modo con avatar. Cada estilo mantiene su organización. La anchura disponible puede cambiar cuántas líneas ocupa un mensaje y cuánto espacio tiene una imagen.

En **Ajustes → Interfaz**, el porcentaje cambia al arrastrar y el tamaño de la interfaz se aplica al soltar. El control tiene una pista más larga y un campo numérico. También se puede usar **Ctrl +** o **Ctrl −**. **Escala normal** y **Ctrl+0** devuelven el tamaño normal. Para conservar la elección dentro de Ajustes hay que pulsar **Guardar cambios**. **Cancelar** restaura la elección anterior.

| Escala extra | Tamaño total |
|---:|---:|
| −20 % | 80 % |
| 0 % | 100 % |
| +50 % | 150 % |
| +300 % | 400 % |

Durante el gesto se conserva el sistema de coordenadas del puntero. Antes la ventana podía cambiar de escala antes de que se recalcularan esas coordenadas. También se ha retirado el segundo manejador de atajos que podía aplicar una escala distinta. A escala extrema, Ajustes se adapta a la ventana para mantener accesibles sus controles. Otras vistas pueden mostrar menos contenido o quedar recortadas en pantallas pequeñas.

## Fotos al cambiar ajustes

Al guardar solo la distancia en píxeles desde el comienzo del mensaje, el lector podía acabar sobre otra foto al cambiar la altura de la fila. El historial ahora recuerda el punto proporcional dentro de la tarjeta que cruza el borde superior. Distingue el mensaje, el origen y el orden de la imagen, además de la cuenta, la generación y el canal. Conserva una sola referencia transitoria, sin almacenar copias de las imágenes. Si la tarjeta desaparece, conserva el mensaje cuando es posible. El desplazamiento manual y el seguimiento de mensajes recientes mantienen prioridad.

El ensayo reproduce un salto de posición. No demuestra que los archivos de la captura original se cambiaran entre sí.

## Stickers

El selector permite filtrar por **Todos**, **Este servidor**, **Packs de Discord**, **Otros servidores** y **Recientes**, y buscar por nombre o pack. Consultar un pack ya no depende del permiso de envío. La app sigue verificando el destino y las condiciones de envío que conoce. Los stickers de otros servidores se muestran solo para consulta y únicamente si sus datos ya llegaron durante la sesión. No se recorre la lista de servidores mediante peticiones nuevas.

- Se solicitan miniaturas de las filas visibles. Lottie y los formatos desconocidos se identifican por nombre. No se ha añadido un reproductor Lottie.
- Hay límites de 320 stickers del servidor actual, 640 oficiales en hasta 32 packs y 320 de servidores observados. Las respuestas del servidor y de packs tienen límites de 256 y 512 KiB. El catálogo puede ser parcial.
- Los identificadores ambiguos se descartan. La retirada de un servidor invalida sus entradas. Se conservan los controles de acceso y la protección frente a envíos duplicados.

El formato de las fuentes está documentado en [Sticker Resource](https://docs.discord.com/developers/resources/sticker) y [Guild Stickers Update](https://docs.discord.com/developers/events/gateway-events#guild-stickers-update). Estas fuentes describen los datos. Los permisos efectivos de una cuenta concreta no se comprobaron.

## Capturas

[Control anterior en 0.20.0](interfaz-0.20.0/after/ajustes.png) · [Discord](ajustes-0.22.0/escala.png) · [Simplificado en ventana estrecha](ajustes-0.22.0/estrecho.png) · [Stickers](ajustes-0.22.0/stickers.png)

Las capturas se generaron con el código de la interfaz, perfiles ficticios y stickers de ejemplo.

## Rendimiento al cambiar los ajustes

| Recorrido | Mediana (ms) | P95 (ms) | RAM inicial (MiB) | Pico durante cambios (MiB) | Al volver al 100 % (MiB) | Otra foto o hueco arriba, de 600 |
|---|---:|---:|---:|---:|---:|---:|
| Sin cambios | 0,336 | 0,400 | 2,89 | 2,92 | 2,97 | 0 |
| Estilo, densidad, formato y espaciado | 1,085 | 1,248 | 2,91 | 3,06 | 3,06 | 0 |
| Lo anterior + zoom, referencia solo al mensaje | 0,709 | 0,908 | 2,92 | 7,07 | 5,06 | 105 |
| Lo anterior + zoom, referencia a la foto | 1,000 | 1,276 | 2,93 | 6,97 | 4,99 | 0 |

Con la referencia a la foto, la desviación máxima fue de 0,18 % de su altura. No hubo recargas de las texturas de los adjuntos ni descargas pendientes. El coste de recolocar la vista incluye un segundo cálculo de posiciones cuando es necesario. En el uso normal el zoom se aplica al soltar el ratón. El ensayo fuerza un tamaño nuevo en cada dibujo.

La mediana al cambiar también la escala subió 0,29 ms con la nueva referencia. Los picos de RAM de los dos recorridos fueron parecidos. Después de volver al 100 %, la RAM permaneció unos 2 MiB por encima de la inicial en ambos casos. Esta prueba sola no permite atribuir esa diferencia a una fuga.

Se prepara el historial en memoria con 60 mensajes y 12 texturas previamente cargadas. La ventana simulada mide 1000 × 1600 píxeles. Las dos últimas filas incluyen seis escalas del 100 al 400 %. La prueba con referencia solo al mensaje desactiva la nueva referencia de foto en el mismo binario. Sirve para aislar el efecto de la corrección. La versión anterior tenía un rango de zoom más corto.

Cada recorrido se ejecuta cinco veces en procesos nuevos, con 120 dibujos por ejecución. Se presentan las medianas de los resultados de las cinco pasadas. P95 es el tiempo bajo el cual terminó el 95 % de los dibujos. El cronómetro incluye el cambio de preferencias y la preparación de la interfaz, sin presentación en GPU. Se mide la RAM privada residente del proceso de prueba después de cada dibujo. La última medición se hace al volver al 100 % y dibujar diez veces. Puede haber picos entre lecturas. Un MiB son 1.048.576 bytes.

Los números no representan el consumo total del cliente ni la latencia de una conexión real. Los 200 MB continúan como referencia orientativa. [Resultados por pasada](ajustes-0.22.0/mediciones.json) · [Prueba reproducible](../crates/app/src/ui/chat/settings_tests.rs)

Para repetir la medición en Windows x64, establecer `ND_REFLOW_MODE` en `steady`, `density`, `row` o `scale`. Ejecutar en procesos separados `cargo test -p notdiscord --release --lib --locked --offline --config profile.release.package.notdiscord.codegen-units=12 settings_reflow_benchmark -- --ignored --nocapture`. La compilación del instalador conserva el perfil de producción del proyecto.

Pasaron **1.152 pruebas automáticas**, con 11 pruebas de ejecución explícita excluidas de la suite habitual. Se ejecutó por separado la medición anterior en 20 procesos. La biblioteca del cliente compiló con 19 advertencias. Se verificaron los 41 archivos del paquete, la revisión compilada y el tamaño y SHA-256 de la descarga pública. No se inició la aplicación ni el instalador. No se usaron cuentas, dispositivos, llamadas ni chats reales.

## Siguiente versión · Tiempos de carga

Propuesta para NotDiscord estándar a partir de la revisión `d0564075`. Estos flujos quedan sin modificar en 0.22.0. La revisión de código confirma dependencias y escrituras. Aún no hay tiempos de usuarios que permitan asignarles un ahorro en milisegundos.

### Qué probar primero

| Prioridad | Espera encontrada | Cambio propuesto | Qué debe mejorar |
|---|---|---|---|
| 1 · Perfil | [La respuesta principal](../crates/app/src/controller/social.rs#L155) puede esperar otra lectura de amigos en común. El lateral y el perfil pueden pedir lo mismo. | Mostrar identidad local y luego biografía al recibir cada dato. Consultar amigos solo si falta el dato y se abre esa sección. Compartir una petición en curso únicamente para el mismo usuario, cuenta, generación y contexto de servidor. | La biografía debe aparecer aunque la segunda consulta tarde o falle. Al abrir lateral y perfil compatibles, basta una consulta principal. |
| 2 · Conversaciones | [Abrir un DM](../crates/app/src/controller.rs#L1325) y confirmar su historial pueden guardar la navegación dos veces. Cada [escritura](../crates/app/src/storage.rs#L116) incluye sincronización con el disco. | Evitar escrituras sin cambios. Pasar la persistencia a un único trabajador, agrupando selecciones rápidas, sin bloquear el chat. Confirmar la última selección con escritura atómica al cerrar. | Al alternar A → B → A con disco lento, el clic responde sin esperar al disco y al reiniciar queda seleccionada A. |
| 3 · Arranque | [Inicialización](../crates/app/src/shared_state.rs#L307) reescribe la configuración. El icono se decodifica dos veces. [Restaurar el chat](../crates/app/src/controller.rs#L2135) puede esperar relaciones. | Leer las preferencias necesarias de una sola instantánea, omitir escrituras idénticas y decodificar el icono una vez. Restaurar el destino en cuanto su catálogo y sus permisos estén confirmados. | Reducir el tiempo hasta la primera ventana utilizable y hasta el último chat disponible. Mantener la instancia única y las migraciones. |
| 4 · Historial confirmado | [La lectura visible](../crates/app/src/controller/visible_read.rs#L246) puede esperar metadatos antes de pedir mensajes. | Evaluar reutilizar metadatos solo si son completos, recientes y de la sesión vigente. Mantener la consulta secuencial en cualquier otro caso. | Menos esperas al volver a un chat autorizado, sin mostrar una página antigua como si fuera la última. |

### Medición y condiciones para aceptar cambios

Primero añadir marcas locales desde el inicio del proceso al primer dibujo interactivo y a la sincronización. Desde el clic, medir por separado el primer texto del chat, la confirmación del historial, la identidad local, la biografía y el avatar. Distinguir tiempo en cola, consulta, disco y presentación. Comparar mediana y P95 en frío y en caliente con la misma secuencia. Registrar cantidad de consultas, bytes y RAM privada residente y comprometida. Guardar solo agregados voluntarios sin identificadores ni contenido.

- Conservar la caché actual de conversaciones con sus límites de ventanas, mensajes y bytes. Evitar precargar conversaciones o perfiles en masa. Si se justifica una caché nueva de perfiles, acotarla por bytes, entradas y antigüedad. No duplicar la caché de avatares.
- Mantener un intento activo por operación coordinada. Respetar sincronización, reconexión, espera del servicio y permisos. Enviar una lectura nueva solo con demanda visible y vigente. No repetir envíos de resultado incierto ni cambiar confirmaciones de lectura, voz o vídeo.
- Separar los resultados por cuenta, generación, usuario y contexto. Retirar accesos revocados. Si varias vistas comparten una consulta, cancelar al perder la última vista interesada. Descartar respuestas tardías. Preservar selección, borradores y posición, distinguiendo historial reciente de páginas ancladas.
- Simular disco lento, red interrumpida, 403/404/429, cambio de permisos y de cuenta, cambios rápidos de chat y cierre durante el guardado. Aceptar cada mejora por separado si reduce el tiempo visible sin más solicitudes ni retención sostenida de memoria. Las pruebas con cuenta o dispositivos requieren autorización aparte.
