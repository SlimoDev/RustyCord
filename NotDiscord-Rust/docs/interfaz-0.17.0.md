# NotDiscord 0.17.0 · Interfaz de escritorio, bandeja y stickers

[Instalador para Windows x64](https://github.com/SlimoDev/RustyCord/releases/tag/NotDiscord-v0.17.0) · [Acta de publicación](../evidence/publication-0.17.0.json) · [Comparador local](interfaz-0.17.0/comparar.html)

## Qué cambia al actualizar

El rediseño se aplica a la aplicación estándar, también con temas personalizados. El cliente conserva los colores elegidos, la opacidad, la escala y la visibilidad del perfil. La combinación predeterminada de colores de versiones anteriores pasa al nuevo tema. En instalaciones nuevas el perfil lateral viene activado. Puedes cambiarlo desde la cabecera de un privado.

| Ancho disponible tras aplicar la escala | Distribución |
|---|---|
| Desde 1.200 puntos | Servidores a la izquierda, conversaciones, chat y perfil lateral opcional. |
| De 840 a 1.199 | Las conversaciones se mantienen a la vista. Abre el perfil desde la cabecera. |
| Menos de 840 | El menú abre la navegación sobre el chat. La búsqueda ocupa un botón. |

La barra superior mide 32 puntos y la cabecera 56. Las columnas de servidores, conversaciones y perfil miden 72, 272 y 248. El tema comparte espaciado, botones, pestañas, campos e indicadores de foco. La selección de una conversación tiene una marca lateral. La franja de llamada muestra el canal de origen y permite volver, controlar cámara y pantalla o colgar. Los selectores de entrada y salida de audio están en el menú de cuenta.

**Ajustes → Interfaz** reúne densidad, escala, tamaño de mensajes, adornos, movimiento y bandeja. En **Colores** puedes elegir el tema NotDiscord o ajustar el tuyo. **Multimedia** contiene dispositivos, sonidos y límites de descarga. **Actividad** agrupa avisos, escritura y detección de juegos. Los fondos con degradado de nombres y las portadas de juegos requieren desactivar el modo ligero.

## El aviso con dos botones

En versiones anteriores a la 0.16.0 se mostraba una acción para instalar, un icono separado para consultar y el texto de la versión disponible. La captura con «Disponible: 0.16.0» corresponde a ese diseño. La [vista de la 0.16.0](interfaz-0.17.0/before/actualizar.png) muestra un solo botón para instalar la 0.17.0. La 0.17.0 resalta ese botón con el color del tema. Ajustes muestra la versión instalada. El menú de cuenta y el de la bandeja permiten consultar sin instalar. El reinicio se aplaza si hay una llamada o emisión activa.

## Cierre a la bandeja de Windows

Activa **Cerrar a la bandeja de Windows** y guarda los cambios. Está desactivado inicialmente. La X y Alt+F4 ocultan la ventana principal y mantienen la sesión, la llamada, el micrófono, la cámara y la emisión en su estado actual. Se detienen los dibujos y las animaciones de la ventana oculta. La aplicación continúa atendiendo las actualizaciones del controlador. Minimizar conserva su comportamiento.

El icono junto al reloj indica medios activos mediante un punto verde y un texto sin nombres. El menú ofrece **Abrir NotDiscord**, **Buscar actualizaciones…** y **Salir de NotDiscord**. Si Windows no confirma el icono, la ventana queda accesible. Abrir de nuevo la misma instalación restaura su ventana. Instalación y cambio de versión conservan su cierre coordinado.

Los borradores permanecen en memoria mientras se oculta la ventana. Si eliges salir desde la bandeja y hay borradores o envíos pendientes, se pide confirmación. Confirmar el descarte no guarda una copia de los mensajes en disco. El comparador incluye una ilustración interactiva del menú. Windows determina su aspecto final.

## Stickers en el chat

El icono entre **GIF** y **Emojis** abre el selector. Busca por nombre o paquete, selecciona una tarjeta y pulsa **Enviar sticker**. Se envía un mensaje independiente. El texto, los adjuntos y la respuesta del borrador permanecen en el editor. El envío incierto se puede comprobar sin enviar de nuevo.

Se ofrecen stickers disponibles del servidor actual y paquetes oficiales cuando se confirma Nitro completo y el destino lo permite. No se consulta el catálogo de todos los servidores. Los elementos sin datos suficientes quedan fuera de la selección. Las miniaturas visibles son estáticas y se solicitan a 64 píxeles. Lottie se identifica por nombre. La aplicación usa reglas conservadoras para los [stickers de Discord](https://docs.discord.com/developers/resources/sticker) y [las suscripciones](https://support.discord.com/hc/en-us/articles/115000435108-What-are-Nitro-Nitro-Basic). No cubre todos los usos de stickers externos de Nitro o Nitro Basic.

## Capturas

El [comparador](interfaz-0.17.0/comparar.html) permite alternar y ver ambas versiones en paralelo. Para abrirlo localmente conserva las carpetas de imágenes. Las pantallas se generaron con egui, datos ficticios y rasterización por CPU. El aviso de 0.18.0 es un ejemplo. La ilustración de la ficha es de [Doki Doki Literature Club!](https://store.steampowered.com/app/698780/Doki_Doki_Literature_Club/).

| Pantalla | 0.16.0 | 0.17.0 |
|---|---|---|
| Chat y perfil | [Antes](interfaz-0.17.0/before/chat.png) | [Después](interfaz-0.17.0/after/chat.png) |
| Tema morado | [Antes](interfaz-0.17.0/before/morado.png) | [Después](interfaz-0.17.0/after/morado.png) |
| Llamada mientras lees un privado | [Antes](interfaz-0.17.0/before/voz.png) | [Después](interfaz-0.17.0/after/voz.png) |
| Ventana de 760 puntos | [Antes](interfaz-0.17.0/before/estrecha.png) | [Después](interfaz-0.17.0/after/estrecha.png) |
| Ajustes | [Antes](interfaz-0.17.0/before/ajustes.png) | [Después](interfaz-0.17.0/after/ajustes.png) |
| Juego | [Antes](interfaz-0.17.0/before/juego.png) | [Después](interfaz-0.17.0/after/juego.png) |
| Emojis | [Antes](interfaz-0.17.0/before/emoji.png) | [Después](interfaz-0.17.0/after/emoji.png) |
| GIF | [Antes](interfaz-0.17.0/before/gif.png) | [Después](interfaz-0.17.0/after/gif.png) |
| GIF en ventana pequeña | [Antes](interfaz-0.17.0/before/gif-mini.png) | [Después](interfaz-0.17.0/after/gif-mini.png) |
| Actualización | [Antes](interfaz-0.17.0/before/actualizar.png) | [Después](interfaz-0.17.0/after/actualizar.png) |

Más vistas de la 0.17.0 · [Stickers](interfaz-0.17.0/after/stickers.png) · [Amigos](interfaz-0.17.0/after/amigos.png) · [Densidad compacta](interfaz-0.17.0/after/compacto.png) · [840 puntos](interfaz-0.17.0/after/medio.png)

## Medición de RAM

La comparación aislada de chat muestra la RAM residente en MB decimales. Se usaron cinco pares de procesos de prueba con datos idénticos y color activado. Se alternó qué versión arrancaba primero. Se tomaron diez lecturas tras 72 repintados por fase. Las columnas de versión muestran la mediana de las cinco medianas por proceso. La última columna muestra la mediana de las cinco diferencias emparejadas. [Descargar lecturas por proceso y fase](interfaz-0.17.0/ram.csv).

| Fase | 0.16.0 | 0.17.0 | Cambio emparejado en MB |
|---|---:|---:|---:|
| Sólo texto | 24,33 | 24,36 | 0,07 |
| Primer emoji de un mensaje | 39,51 | 40,29 | 0,34 |
| Seis nombres con emoji | 40,80 | 40,87 | 0,07 |
| Recorrido de 24 nombres | 42,88 | 42,65 | 0,17 |

Cada prueba usa la misma ventana de 1.280 × 800 y siete conversaciones. Los 24 nombres se recorren en grupos de seis. El primer uso del renderizado de emojis en Windows explica gran parte de la diferencia entre texto y color. El CSV incluye la memoria privada comprometida. No debe sumarse a la residente.

Se ejecutaron también dos pruebas de carga adicionales sin sesión, red externa ni dispositivos. Se tomaron muestras de RAM residente aproximadamente cada 200 ms. Cada fila corresponde a un proceso independiente de prueba.

| Carga | Duración | Ciclos | Lecturas | Promedio | Máximo observado |
|---|---:|---:|---:|---:|---:|
| Abrir y cerrar el selector, variar glifos y tamaños | 61,5 s | 16 | 296 | 94,29 MB | 123,12 MB |
| Miniaturas, GIF, caché de avatares y cancelación | 62,8 s | 10 | 298 | 58,45 MB | 67,53 MB |

El promedio del ensayo intensivo de emojis excede en 4,29 MB la referencia de 90 MB para uso habitual. Los límites de las cachés se respetaron en ambos ensayos. Las muestras pueden omitir picos entre lecturas.

Las mediciones se hicieron con ejecutables de prueba sin optimizar, sin cuenta ni llamada. No incluyen el proceso de medios de una sesión real ni memoria de GPU. No permiten confirmar un promedio habitual de 60–90 MB ni el máximo de 200 MB durante una llamada con pantalla compartida. Para reducir memoria, conserva el modo ligero, reproduce los GIF manualmente y reduce el límite de descarga si no necesitas originales grandes.

## Comprobaciones y límites

Pasaron **1.090 pruebas** de las bibliotecas y del ejecutable. De las cinco pruebas opcionales se ejecutaron por separado las dos de carga. Se comprobaron los cambios de distribución a 760, 839, 840, 1.199, 1.200 y 1.280 puntos. En Ajustes se comprobó el pie de las cuatro pestañas hasta el 150 % de zoom. Se verificaron los colores de texto en superficies opacas, la migración de preferencias, el envío sin menciones y la deduplicación de confirmaciones. La prueba de Windows construyó e inspeccionó el menú nativo sin mostrarlo. Se compararon el tamaño y el SHA-256 del instalador descargado con los del paquete local.

Quedan pendientes las pruebas con cuenta y dispositivos, la instalación interactiva, el ciclo real de ocultar y restaurar durante una llamada, el reinicio de Explorer y la comprobación con lector de pantalla y varios monitores. Las pruebas de geometría y teclado no constituyen una certificación de accesibilidad. NotDiscord+ conserva su versión.
