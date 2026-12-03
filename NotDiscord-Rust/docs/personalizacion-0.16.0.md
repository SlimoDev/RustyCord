# NotDiscord 0.16.0 · GIF, perfiles y espacio de chat

[Instalador para Windows x64](https://github.com/SlimoDev/RustyCord/releases/tag/NotDiscord-v0.16.0) · [Acta de publicación](../evidence/publication-0.16.0.json) · [Mediciones por proceso](personalizacion-0.16.0/ram.csv)

## GIF y búsqueda

Pulsa **GIF** junto al mensaje. Puedes explorar Populares o Categorías, volver a Recientes o Guardados, o escribir y pulsar **Buscar**. La miniatura inserta el enlace en el borrador. **▶** reproduce la animación sin insertarla y **☆** administra el favorito. Los resultados siguen visibles mientras se carga otra página. Los controles se redistribuyen según el ancho disponible.

Se corrigieron tres causas de tarjetas vacías o inmóviles. Una portada podía sustituir al archivo animado. Un enlace antiguo podía desplazar al vigente cuando un bot adjuntaba la misma imagen en varias partes del mensaje. Detener una animación podía cancelar también la descarga de imágenes estáticas. Ahora se conservan las variantes por separado y el reintento puede resolver de nuevo una fuente caducada. El selector descarta respuestas de búsquedas anteriores y diferencia el catálogo vacío, el error de consulta y la miniatura que falló.

Si una animación no arranca, comprueba **Permitir animaciones GIF y emojis personalizados** y el límite de descarga en Ajustes. Reducir movimiento permite iniciar un GIF manualmente. Si el chat ya está usando el reproductor, detenlo para previsualizar otro en el selector. El proveedor debe ofrecer GIF o WebP animado. Un MP4 o WebM sin alternativa compatible conserva el enlace y la portada disponible. No se incorporó un reproductor de vídeo web.

## Personalización

- En **Ajustes → Perfiles y adornos** puedes cambiar el color de los emojis, la visibilidad de las etiquetas, el resaltado y el modo ligero. Las etiquetas de servidor son las insignias cortas junto al nombre. Se muestran cuando los datos de Discord las incluyen.
- El modo ligero deja el fondo plano y omite emblemas. Al desactivarlo se puede dibujar un degradado local con la [paleta de Discord](https://docs.discord.com/developers/resources/user#nameplate). No reproduce el arte animado de la tienda. Para los emojis se usa el catálogo y el soporte gráfico de Windows.
- El chat muestra hasta tres [stickers](https://docs.discord.com/developers/resources/sticker) recibidos por mensaje como imágenes fijas PNG, APNG o GIF. Lottie y formatos desconocidos conservan el nombre. El reintento de descarga mantiene reservado el espacio.
- Pulsar una mención de juego abre una ficha con los datos disponibles. Se respetan las restricciones de contenido. La pestaña de comunidades sólo identifica servidores ya conocidos. El enlace de Steam requiere un identificador válido. La ficha puede ser parcial y el modo ligero omite la portada.
- En ventanas estrechas el menú permite abrir la navegación sin restar espacio permanente al historial. Se comparte la altura de fila con el cálculo de desplazamiento. La ventana de Ajustes conserva su escala al previsualizar el zoom. El aviso de actualización reúne el icono, la acción y la versión en un solo botón.

## Comparación visual

[Comparador interactivo para abrir localmente](personalizacion-0.16.0/comparar.html). En GitHub puedes abrir las imágenes de la tabla.

| Pantalla | 0.15.0 | 0.16.0 |
|---|---|---|
| Selector de GIF | [Populares](personalizacion-0.16.0/before/gif.png) | [Búsqueda](personalizacion-0.16.0/after/gif.png) · [Ventana pequeña](personalizacion-0.16.0/after/gif-mini.png) |
| Privados y actualización | [Antes](personalizacion-0.16.0/before/chat.png) | [Modo completo](personalizacion-0.16.0/after/chat.png) |
| Chat estrecho | [Antes](personalizacion-0.16.0/before/estrecha.png) | [Después](personalizacion-0.16.0/after/estrecha.png) |
| Preferencias y juegos | — | [Ajustes](personalizacion-0.16.0/after/ajustes.png) · [Ficha](personalizacion-0.16.0/after/juego.png) |

Son pantallas dibujadas por el código de ambas versiones con egui, rasterizadas por CPU al 100 %. Se simularon identidades, miniaturas, mensajes y el aviso 0.17.0. El aviso sirve para comprobar el botón. La ilustración de ejemplo corresponde a [Doki Doki Literature Club!](https://store.steampowered.com/app/698780/Doki_Doki_Literature_Club/).

## RAM en Windows

**Vale la pena mantener el color y la reproducción manual.** La primera carga del sistema de emojis tiene el mayor coste, que también existía en la versión anterior. Si aparecen emojis en la lista de nombres antes de abrir un mensaje, ese coste puede adelantarse al inicio.

Medianas de RAM residente en MB decimales. La prueba aislada de interfaz dibuja un chat con siete entradas. Se usaron cinco procesos nuevos por configuración en orden alternado, 72 repintados por fase y 10 lecturas por proceso y fase. Se tomó la mediana de cada proceso y después la de las cinco repeticiones.

| Fase | 0.15.0 | 0.16.0 sin color en nombres | 0.16.0 con color |
|---|---:|---:|---:|
| 0 · Sólo texto | 23,76 | 24,09 | 24,30 |
| 1 · Primer emoji en mensaje | 39,08 | 39,93 | 39,99 |
| 2 · Seis nombres con emoji | 39,10 | 39,94 | 40,57 |
| 3 · Recorrer 24 nombres en grupos de seis | 39,36 | 41,14 | 42,53 |

La mediana del aumento al cargar el primer emoji fue **15,72 MB** con color y **15,36 MB** en 0.15.0. Descontando la fase 1 en cada proceso y comparando activado y desactivado por pares, el coste del color fue **0,61 MB** con seis nombres y **1,91 MB** con 24. La mediana de la diferencia emparejada entre ambas versiones completas en la última fase fue **3,38 MB**.

En otros cinco procesos se generó un GIF de 160 × 96 con 64 fotogramas. El CSV distingue inicio, decodificación, reproducción y parada. Respecto al inicio, la mediana durante la reproducción aumentó **5,07 MB residentes** y **3,95 MB privados**. Tras detenerla quedaron **0,97 MB residentes** y **0,04 MB privados** adicionales. Una parada aislada no permite evaluar fugas a largo plazo.

Son ejecutables de prueba sin optimizar, sin GPU, sesión, historial real ni procesos de llamada. Se midieron WorkingSetSize y PrivateUsage por separado. No se deben sumar las columnas ni extrapolar estos resultados al objetivo de 60–90 MB habituales, 40 MB en reposo y 200 MB de pico al compartir.

### Cómo contener el consumo

- Por defecto se conserva el color, con adornos ligeros. Si importa especialmente la memoria al abrir la aplicación, desactiva el color en nombres. La caché Unicode admite hasta 2 MiB o 256 texturas.
- Se solicitan miniaturas visibles de hasta 192 píxeles. Una sola animación activa comparte una textura, con hasta 30 actualizaciones por segundo y 8 MiB de fotogramas reducidos. Ese límite excluye el archivo comprimido, los buffers temporales y la GPU.
- La caché del catálogo vuelve a comprobar la antigüedad al consultar. Admite ocho consultas, hasta 4 MiB de datos serializados y 60 segundos de vigencia. El tamaño serializado aproxima el contenido y no incluye la sobrecarga de los objetos.
- Si la medición en uso real supera el objetivo, el siguiente paso es medir por separado la interfaz y el proceso de medios, reducir las miniaturas durante llamadas y probar decodificación progresiva con una ventana corta de fotogramas. Conviene repetir la prueba de voz y pantalla durante más de 15 minutos antes de reducir calidad o tocar el audio.

## Verificación y pendientes

Pasaron **1.071 pruebas** de las tres bibliotecas. Cinco pruebas especiales quedaron omitidas por defecto. Se repitieron 37 casos seleccionados cinco veces. Se revisaron las nueve imágenes, los destinos del comparador y la compilación optimizada de todos los objetivos. En una prueba adicional con el reproductor y sin cuenta se observaron los 15 fotogramas de las variantes públicas [GIF](https://media.giphy.com/media/JIX9t2j0ZTN9S/giphy.gif) y [WebP](https://media.giphy.com/media/JIX9t2j0ZTN9S/giphy.webp) de GIPHY con una textura por reproducción.

Quedan pendientes las búsquedas con cuenta, la validación del catálogo de otros proveedores, la medición en llamada y la instalación interactiva. No se abrió ninguna cuenta ni se usaron cámaras, micrófonos o pantallas compartidas.

Las próximas funciones del plan son el cierre a la bandeja de Windows con menú, un selector para enviar stickers según los permisos y una ficha de juegos más completa. La edición de perfiles de juego, los efectos animados y la reproducción local de vídeos MP4/WebM requieren trabajo adicional. NotDiscord+ conserva su versión anterior.
