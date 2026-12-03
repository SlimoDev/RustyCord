# NotDiscord 0.20.0 · Dos estilos de escritorio

La edición estándar para Windows incorpora un estilo inspirado en Discord y mantiene la distribución anterior como **Simplificado**. Sigue siendo la interfaz nativa de NotDiscord, con su propia tipografía, iconos y funciones. La versión sube de 0.19.0 a 0.20.0 por la incorporación de opciones de escritorio. Es una entrega mediana. NotDiscord+ mantiene su versión.

## Elegir un estilo

En **Ajustes → Interfaz → Estilo de escritorio**, selecciona **Discord** y pulsa **Guardar cambios**. Puedes ver el resultado antes de guardarlo. **Cancelar** recupera el estilo anterior. Para volver a la disposición de la 0.19.0 elige **Simplificado**. No hay que reiniciar.

El estilo inicial sigue siendo Simplificado. Los ajustes existentes mantienen el zoom, la densidad, los colores y la visibilidad de los paneles. Al usar Discord con los colores de fábrica se aplica un fondo gris oscuro. Con una paleta personalizada, selecciona **Oscuro** si quieres el aspecto de estas capturas. **Propio** vuelve a los colores guardados. Puedes cambiar fondos, separadores, acento, opacidad y desenfoque en **Colores**.

### Qué cambia en el estilo Discord

- Barra superior con el contexto, columna de servidores, categorías con iconos, cabeceras y paneles de miembros adaptados al ancho disponible.
- **Buscar conversación** filtra los mensajes directos y grupos que ya tienes. Muestra hasta ocho coincidencias. Intro abre la primera. La búsqueda de mensajes sigue en la cabecera del chat.
- Los nombres leídos mantienen peso normal. Los no leídos aparecen en negrita y las menciones se distinguen con un contador.
- El editor de mensajes, los controles al pasar el cursor y los menús ocupan menos espacio. El registro y las invitaciones se encuentran en el menú de la cabecera del chat.
- En llamada, las tarjetas de voz agrupan avatar y nombre cuando hay sitio. El botón rojo de colgar es más ancho. El estado de llamada y tu perfil comparten el ancho de ambas columnas izquierdas.
- Ajustes usa un menú lateral si cabe. En una ventana estrecha reaparecen las pestañas. El selector de GIF se sitúa cerca del editor cuando hay espacio.

### Qué aprovecha también Simplificado

Tomamos como referencia las [opciones oficiales de apariencia de Discord](https://support.discord.com/hc/en-us/articles/207260127-How-to-Change-Discord-Color-Themes-and-Customize-Appearance-Settings). Las preferencias son locales y compartidas entre los dos estilos.

| Opción | Qué permite |
|---|---|
| Navegación compacta, normal o amplia | Ajustar cuántas conversaciones caben sin cambiar el tamaño del texto del chat. |
| Mensajes con avatar o compactos | Conservar la identificación visual o mostrar hora y nombre con más texto por pantalla. |
| Separación entre grupos | Usar la del estilo o elegir 0, 4, 8, 16 o 24 px lógicos. |
| Propio, Ceniza, Oscuro, Ónix y Claro | Cambiar de paleta sin perder los colores propios. |
| Zoom, tamaño del texto y movimiento | Mantener los ajustes previos al cambiar de distribución. |
| Vista previa de GIF | Activarla en **Ajustes → Multimedia** para el selector. Está desactivada inicialmente y respeta **Reducir movimiento**. |

## Comparación visual

[Comparador interactivo para abrir localmente](interfaz-0.20.0/comparar.html). GitHub permite abrir directamente cada PNG de esta tabla. Las imágenes proceden de la interfaz egui de ambas revisiones con las mismas identidades y mensajes ficticios. Se dibujaron sin abrir el cliente. La rasterización, las sombras y la transparencia pueden diferir de la presentación final en la GPU de Windows.

| Pantalla | Antes · 0.19.0 | 0.20.0 Simplificado | 0.20.0 Discord |
|---|---|---|---|
| Mensajes directos | [Abrir](interfaz-0.20.0/before/chat.png) | [Abrir](interfaz-0.20.0/simplified/chat.png) | [Abrir](interfaz-0.20.0/after/chat.png) |
| Canales y miembros | [Abrir](interfaz-0.20.0/before/servidor.png) | [Abrir](interfaz-0.20.0/simplified/servidor.png) | [Abrir](interfaz-0.20.0/after/servidor.png) |
| Llamada | [Abrir](interfaz-0.20.0/before/llamada.png) | [Abrir](interfaz-0.20.0/simplified/llamada.png) | [Abrir](interfaz-0.20.0/after/llamada.png) |
| Selector de GIF | [Abrir](interfaz-0.20.0/before/gif.png) | [Abrir](interfaz-0.20.0/simplified/gif.png) | [Abrir](interfaz-0.20.0/after/gif.png) |
| Amigos | [Abrir](interfaz-0.20.0/before/amigos.png) | [Abrir](interfaz-0.20.0/simplified/amigos.png) | [Abrir](interfaz-0.20.0/after/amigos.png) |
| Ajustes | [Abrir](interfaz-0.20.0/before/ajustes.png) | [Abrir](interfaz-0.20.0/simplified/ajustes.png) | [Abrir](interfaz-0.20.0/after/ajustes.png) |
| Ventana estrecha | [Abrir](interfaz-0.20.0/before/estrecho.png) | [Abrir](interfaz-0.20.0/simplified/estrecho.png) | [Abrir](interfaz-0.20.0/after/estrecho.png) |
| Densidad compacta | [Abrir](interfaz-0.20.0/before/compacto.png) | [Abrir](interfaz-0.20.0/simplified/compacto.png) | [Abrir](interfaz-0.20.0/after/compacto.png) |

En el ejemplo compacto, la 0.19.0 solo compacta la navegación. En los dos ejemplos de la 0.20.0 también está activado el modo de mensajes compactos.

### Antes

![Llamada en la versión anterior](interfaz-0.20.0/before/llamada.png)

### Después

![Llamada en el estilo Discord](interfaz-0.20.0/after/llamada.png)

## RAM de las tres interfaces

Medias de RAM residente del proceso, en MB decimales. Se incluyen páginas compartidas. El [archivo de mediciones](interfaz-0.20.0/mediciones.json) incluye mínimos, máximos, memoria privada residente y memoria comprometida.

| Escena | 0.19.0 | Simplificado | Discord | Discord frente a Simplificado |
|---|---:|---:|---:|---:|
| Chat con perfiles y sticker | 49,44 | 48,95 | 49,74 | +0,79 |
| Selector de GIF con imágenes estáticas | 50,46 | 50,92 | 50,91 | −0,01 |
| Llamada simulada de dos personas | 49,43 | 49,97 | 49,88 | −0,09 |

El pico observado en las 540 lecturas fue **51,54 MB**. La RAM privada residente media del chat fue de **14,90 / 14,50 / 15,34 MB**, respectivamente. La diferencia entre estilos es menor que la variación entre varias ejecuciones del mismo estilo.

Cada combinación de versión, estilo y escena se ejecutó tres veces en un proceso nuevo a 1280 × 800. Invertimos el orden en la segunda ronda. Se dibujaron 32 actualizaciones con 30 ms de pausa y se midieron las últimas 20 con el mismo contador que usa el panel. Utilizamos una compilación de prueba sin optimización para preparar y triangular la interfaz con avatares, perfiles, etiquetas y medios precargados. El muestreo excluyó la rasterización del PNG, GPU, red, sesiones reales, sonido y captura de pantalla.

**Estos valores describen el proceso de prueba.** Para comprobar los objetivos de 60–90 MB de media y hasta 200 MB durante una llamada con pantalla compartida, usa **Ajustes → Rendimiento → Medir y guardar 30 min** con el mismo contenido y resolución en cada estilo. Ese panel suma la RAM privada del cliente y sus procesos multimedia.

## Historial largo

El [historial](../crates/app/src/ui/chat/row_layout.rs) ahora conserva medidas exactas de las filas de texto estables. Fuera de la ventana y su margen de 160 puntos, reutiliza esas medidas. La tabla solo conserva filas de la pasada actual. Se vuelve a medir cuando cambia la identidad, el contenido, la agrupación, la geometría, la fuente, el zoom o la presentación. El historial mantiene el ancla al cargar mensajes anteriores. La selección, la copia y los elementos con medios o estado dinámico conservan el recorrido que necesitan.

Se ejecutó el [ensayo del historial](../crates/app/src/ui/performance/tests.rs) con compilaciones optimizadas de ambas revisiones. Se hicieron cinco recorridos de 20, 200 y 20 mensajes por versión o estilo, alternando el orden. Cada fase descarta 12 actualizaciones de calentamiento y mide las 120 siguientes. Ventana de 1280 × 800, mensajes con negrita y dos líneas, cursor en movimiento y sin medios. Los tiempos están en milisegundos. Las tres primeras cifras de cada fila son medianas de las medias por ejecución.

| Versión o estilo | 20 al empezar | 200 | 20 al volver | Máximo con 200 | Más de 16,67 ms con 200 |
|---|---:|---:|---:|---:|---:|
| 0.19.0 | 0,50 | 4,02 | 0,53 | 7,86 | 0 de 600 |
| Simplificado | 0,42 | 0,75 | 0,44 | 2,19 | 0 de 600 |
| Discord | 0,44 | 0,73 | 0,45 | 2,30 | 0 de 600 |

Con 200 mensajes, el tiempo típico para preparar la interfaz se redujo **81,28 %** en Simplificado y **81,80 %** en Discord frente a la 0.19.0. Se mide el trabajo de egui sin presentación en GPU. No son FPS ni tiempos de red. Las conversaciones llenas de medios interactivos y el primer recorrido sin medidas guardadas pueden beneficiarse menos.

La 0.19.0 dio 2,68 ms en el [informe anterior](rendimiento-0.19.0.md). El tiempo absoluto varía entre sesiones. Aquí comparamos las dos versiones medidas de nuevo en la misma ronda.

Para repetir la prueba en PowerShell desde la raíz Rust, usa `$env:NOTDISCORD_BENCH_DISCORD="1"` para Discord y `"0"` para Simplificado. Ejecuta `cargo test -p notdiscord --lib --release --locked performance_bench_offline_chat -- --ignored --nocapture`.

## GIF y recursos

- Se inicia la decodificación cuando la vista correspondiente está visible. Si se abandona, se descartan resultados tardíos. Una cola ocupada puede reintentarse. Se reutiliza una misma textura y se busca el fotograma por tiempo acumulado.
- La vista previa opcional espera 250 ms con el cursor sobre la tarjeta. Tiene un límite de 2 MiB para los fotogramas preparados y no desplaza una reproducción manual.
- Las miniaturas animadas del selector se ajustan hasta 192 × 192. En el chat el máximo es 360 × 220. El visor pide más resolución dentro del presupuesto de 8 MiB y de los límites del decodificador. Se mantiene una animación GIF a la vez y hasta 30 fotogramas por segundo. Estos límites no incluyen los archivos comprimidos, las imágenes estáticas ni los búferes temporales del decodificador.

Se repitió el [ensayo multimedia](../crates/app/src/ui/resources/p2_offline_soak.rs) con imágenes, un GIF de 24 fotogramas y vídeo sintético. Cuatro procesos optimizados recorrieron la misma secuencia durante unos 35 segundos cada uno. Lecturas cada 250 ms en MiB, que pueden omitir picos breves.

| Orden | Versión | Ciclos | Pico residente | Pico privado comprometido |
|---|---|---:|---:|---:|
| 1 | 0.19.0 | 27 | 22,57 | 18,04 |
| 2 | 0.20.0 | 26 | 38,19 | 18,07 |
| 3 | 0.20.0 | 27 | 28,34 | 20,41 |
| 4 | 0.19.0 | 25 | 28,43 | 20,08 |

Se liberaron las texturas y los fotogramas pendientes en los 105 ciclos. El primer par tuvo un pico residente **15,62 MiB mayor** en 0.20.0. En el segundo par fue **0,09 MiB menor**. El pico privado comprometido aumentó 0,03 y 0,33 MiB, respectivamente. Este ensayo mixto no demuestra una reducción general del pico de RAM ni permite atribuir las diferencias al GIF en particular.

## Verificación y alcance

La revisión `ce3af50719f88fd08961db9f38acff8482214295` pasó 1.130 pruebas automáticas. Entre ellas están las comprobaciones de navegación por teclado, geometría de las cabeceras, zoom, anclaje al cargar el historial, persistencia de preferencias, cargas canceladas y temporización de una secuencia de 400 fotogramas. Se comprobó la compilación de producción y la identidad del [instalador público](../evidence/publication-0.20.0.json). No se ejecutaron el instalador ni el cliente. Quedan sin medir las llamadas reales, el consumo de GPU, la latencia de los proveedores de GIF y la respuesta en una cuenta con muchos servidores. Los resultados no establecen paridad de rendimiento con Discord o RustCord.
