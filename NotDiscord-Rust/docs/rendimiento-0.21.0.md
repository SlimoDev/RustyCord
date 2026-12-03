# NotDiscord 0.21.0 · RAM, vídeo y listas de servidores

Windows x64 · 3 de diciembre de 2026 · [Instalador](https://github.com/SlimoDev/RustyCord/releases/tag/NotDiscord-v0.21.0) · [Verificación de la descarga](../evidence/publication-0.21.0.json) · [Resultados por ejecución](rendimiento-0.21.0/mediciones.json)

El mayor ahorro de RAM se dio al cargar un GIF de 15,12 MiB. El pico bajó **14,80 MiB** y preparar la animación tardó **7,77 ms más**. En vídeo opaco a 720p, el tiempo medio de preparación de cada imagen bajó **76,5 %** a cambio de conservar 3,52 MiB entre fotogramas. Para 12.000 miembros, preparar las filas visibles pasó de **1,42 ms a 0,009 ms** con el índice ya construido.

En la prueba conjunta hubo variación entre pasadas y los intervalos de los picos de RAM se solapan. Con esta muestra no puede afirmarse que disminuya el consumo global en una llamada.

**60–90 MB de uso habitual y 200 MB al compartir pantalla siguen siendo referencias.** Cruzarlas no vacía la RAM, no interrumpe llamadas ni cambia la resolución o los FPS. Ambos estilos comparten las mejoras. La protección de tamaño por archivo sigue siendo independiente.

## Qué cambió en Ajustes → Rendimiento

| Antes | Ahora |
|---|---|
| RAM, pico, percentil 95 general y cantidad de lecturas superiores a 200 MB | También se ve el percentil 95 por actividad, el tiempo acumulado y la racha más larga por encima de 200 MB |
| Había que observar el panel al dejar de compartir o al colgar | La sesión manual registra cuánto tarda el consumo en regresar al nivel previo |
| Informe local de formato 1 | El lector acepta los formatos 1 y 2. No calcula datos nuevos a partir de informes antiguos |

[Panel anterior, capturado en 0.19.0 y mantenido en 0.20.0](rendimiento-0.19.0/panel.png) · [Ahora en el estilo Discord](rendimiento-0.21.0/discord.png) · [Ahora en Simplificado, ventana estrecha](rendimiento-0.21.0/estrecho.png) · [Comparativa del rediseño de 0.20.0](interfaz-0.20.0.md)

Las capturas se generaron con el código de la interfaz y datos de ejemplo. Los valores del panel ilustran cómo leer una sesión. Los resultados experimentales están más abajo.

![Detalle del panel con datos de ejemplo](rendimiento-0.21.0/panel.png)

### Cómo interpretar las cifras

- La RAM suma la memoria privada residente del cliente y sus procesos multimedia. El panel la separa de la memoria privada comprometida. No mide VRAM ni suma páginas compartidas de Windows. MB equivale a un millón de bytes y MiB a 1.048.576 bytes.
- El P95 es el consumo que no superó el 95 % de las últimas 600 lecturas completas. El conjunto y cada actividad tienen su propia ventana. El mínimo, la media y el pico abarcan la medición completa.
- Se toma una muestra aproximadamente cada tres segundos. Se suma el tiempo entre dos lecturas completas de la misma actividad, ambas superiores a 200 MB. Un hueco de más de cuatro segundos, una lectura incompleta, la suspensión del PC o un cambio de actividad observado cortan la racha. Puede haber picos entre muestras que no se detecten.
- Al dejar de compartir o colgar se compara con la mediana de las tres últimas lecturas válidas y consecutivas de la actividad a la que se vuelve. Se admite un margen de 5 MB o del 10 % del nivel anterior, el mayor de los dos. Dos lecturas consecutivas dentro del margen confirman el regreso. Se indica el tiempo de la primera. Cada tipo de transición conserva el evento más reciente. Si falta una referencia o se interrumpe la observación, el panel lo indica.

### Medición voluntaria en una llamada

1. En **Ajustes → Rendimiento**, pulsa **Medir y guardar 30 min**. Deja al menos 15 segundos en el chat y después otros 15 en voz antes de compartir.
2. Comparte unos 10 minutos. Para distinguir el coste de enviar y recibir vídeo, deja un tramo con cada actividad.
3. Detén la pantalla y sigue en voz. Después de colgar, vuelve al chat y espera cinco minutos. Puedes cerrar Ajustes y seguir usando el cliente.
4. Usa **Detener y guardar** si terminas antes de los 30 minutos. Puedes consultar el informe con `.\scripts\read-performance.ps1 -Kind session`.

La opción de guardar al terminar cada llamada no cubre los minutos posteriores a colgar. Los archivos voluntarios se guardan en `%LOCALAPPDATA%\NotDiscord\shared`. Contienen contadores locales, sin nombres ni mensajes. No hay envío automático.

## Comparación de rendimiento

Pruebas locales sin cuenta, dispositivos, tráfico de Discord ni GPU de presentación. Cada prueba aislada compara el algoritmo anterior y el nuevo en una misma compilación optimizada. La prueba conjunta compara dos ejecutables de pruebas, uno de cada versión. Los picos de los procesos de prueba no representan el consumo absoluto del cliente en una llamada. No se deben sumar los ahorros entre pruebas.

### GIF grande en el visor

Un GIF local de 15,12 MiB, 512 × 512 y 44 fotogramas. Medianas de tres procesos nuevos por recorrido en orden alternado. La huella de los píxeles, los tamaños y las duraciones fue idéntica. La RAM se muestreó cada dos milisegundos. El tiempo hasta disponer de la animación incluye la lectura local y la preparación del lote que entrega el visor. Excluye Internet y el dibujo en pantalla.

| Métrica | Antes, en RAM | Ahora, con temporal |
|---|---:|---:|
| Pico privado residente (MiB) | 25,35 | 10,55 |
| Pico privado comprometido muestreado (MiB) | 28,06 | 12,59 |
| Lectura inicial (ms) | 8,90 | 9,67 |
| Animación disponible (ms) | 120,06 | 127,83 |
| Lectura lógica del proceso (MiB) | 15,12 | 45,37 |
| Escritura lógica del proceso (MiB) | 0,00 | 15,12 |

La lectura y la escritura lógicas incluyen la caché de Windows. No equivalen al tráfico físico del disco. Un disco lento puede aumentar la espera.

Solo los archivos con firma GIF que pasan de 2 MiB usan un temporal exclusivo con borrado al cerrar. Los más pequeños y los WebP mantienen el recorrido en RAM. Si el temporal no se puede crear, la misma descarga puede continuar en RAM, respetando su límite. Si falla una escritura posterior, se cancela la carga y se descarta el archivo parcial. Se probó la falta de espacio con un fallo de escritura simulado. Los presupuestos de fotogramas preparados siguen en 8 MiB para el visor y 2 MiB para la previsualización.

### Preparación de vídeo a 1280 × 720

Medianas de cinco ejecuciones por recorrido. En cada una se omiten los 12 primeros fotogramas y se miden 240. En la segunda escena uno de cada 877 píxeles tiene transparencia. Los tiempos corresponden únicamente a preparar los colores para la textura. No incluyen la GPU, el códec ni el envío de vídeo.

| Escena | Media anterior (ms) | Media nueva (ms) | P95 anterior (ms) | P95 nuevo (ms) |
|---|---:|---:|---:|---:|
| Opaca | 0,920 | 0,216 | 1,124 | 0,271 |
| Con transparencia | 0,919 | 0,315 | 1,157 | 0,409 |

El cliente puede conservar una imagen de 3,52 MiB entre fotogramas a esta resolución. Solo la reutiliza cuando el renderizador ha terminado de usarla. Deja de retenerla al ocultar o desconectar el vídeo, al suspender la vista o tras dos segundos de inactividad. En la escena opaca, la RAM privada entre fotogramas pasó de 4,80 a 8,32 MiB. Tras soltar la imagen fue de 4,80 y 4,80 MiB respectivamente. Los píxeles con transparencia se convierten de forma individual.

### Canales y miembros

Medianas de cinco ejecuciones. Se midieron la preparación y el recorrido de las filas, sin el resto del dibujo de la ventana. La reutilización evita ordenar de nuevo los miembros y permite omitir grupos que quedan fuera de la vista.

| Lista | Elementos | Antes por dibujo (µs) | Con índice por dibujo (µs) | Construir índice (µs) | Índice retenido (KiB) |
|---|---:|---:|---:|---:|---:|
| Canales | 28 | 2,848 | 0,290 | 2,644 | 0,72 |
| Miembros | 80 | 7,504 | 0,065 | 7,029 | 1,37 |
| Canales | 1004 | 253,195 | 12,135 | 81,512 | 23,84 |
| Miembros | 12000 | 1417,175 | 9,100 | 365,665 | 98,05 |

Los índices se reconstruyen cuando cambian los datos relevantes. Cada panel puede retener como máximo 256 KiB de índice. Si lo excede, reconstruye las filas cuando se necesitan. Los nombres, roles y avatares siguen en el modelo compartido.

### Carga multimedia conjunta

Dos ejecuciones por versión en orden alternado de ida y vuelta, de unos 35 segundos cada una. Se repiten ciclos con imágenes, una animación y tres fuentes sintéticas de vídeo. Se muestrea el proceso de prueba cada 100 ms. La memoria residente total también incluye páginas compartidas. Los máximos de las columnas pueden ocurrir en momentos distintos.

| Versión y pasada | Ciclos completos | Pico privado residente (MiB) | Pico residente total (MiB) | Pico privado comprometido (MiB) |
|---|---:|---:|---:|---:|
| 0.20.0 · 1 | 28 | 18,83 | 45,38 | 20,31 |
| 0.21.0 · 1 | 28 | 16,99 | 26,00 | 20,23 |
| 0.21.0 · 2 | 27 | 18,70 | 28,80 | 20,15 |
| 0.20.0 · 2 | 27 | 18,53 | 28,93 | 20,14 |

Se liberaron los recursos supervisados al terminar cada ciclo. Esta prueba corta permite detectar retenciones en esos recorridos. No reproduce la duración, los procesos de voz, la carga de red ni la GPU de una llamada.

## Verificación

Pasaron 1.145 pruebas automáticas del espacio de trabajo. Diez pruebas de ejecución explícita están excluidas de la suite normal. Se ejecutaron por separado las comparaciones de GIF, vídeo, listas y la carga multimedia. También se comprobaron los informes de formatos 1 y 2, el caso sin referencia, interrupciones de medida y el panel en ventanas de distintos tamaños.

La biblioteca del cliente compiló con 19 advertencias. Se verificaron la compilación optimizada, la identidad del ejecutable, el contenido del paquete y la huella SHA-256 de la descarga pública. No se ejecutó el instalador ni se abrió una sesión personal. Queda pendiente contrastar el resultado en una llamada larga con pantalla compartida y recepción de vídeo.

Las pruebas aisladas están en [GIF](../crates/app/src/ui/resources/gif_body_tests.rs), [vídeo](../crates/app/src/ui/video.rs) y [listas](../crates/app/src/ui/shell/row_index_tests.rs). Se pueden repetir desde esta carpeta con `cargo test --release -p notdiscord --lib --locked --offline NOMBRE -- --ignored --nocapture`, sustituyendo `NOMBRE` por `compare_large_gif_storage`, `video_upload_bench` o `shell_row_index_benchmark`. Para el recorrido previo de vídeo, establece `ND_VIDEO_BASE=1`. Usa `0` para el nuevo.
