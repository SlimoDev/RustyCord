# Adjuntos de chat en NotDiscord 0.30.0

Actualización mediana de la edición estándar de Windows. Añade acciones de archivo en el chat y un reproductor a petición. El [acta de publicación](../evidence/publication-0.30.0.json) identifica las fuentes y el instalador.

## Acciones en ambos estilos

| Adjunto recibido | Opciones |
| --- | --- |
| Audio y vídeo compatibles | Reproducir en una ventana de NotDiscord o descargar el original |
| Imagen o GIF | Conservar la vista previa y descargar el archivo |
| HTML, XHTML y SVG | Ver el código como texto o descargar |
| Texto, Markdown, registros, JSON, XML, CSV y otros formatos de texto | Ver texto o descargar |
| PDF, ZIP y otros archivos | Descargar |

**Reproducir** prepara una copia temporal completa antes de abrir la ventana. El progreso se muestra en **Archivos**, donde también puedes cancelar. La ventana usa controles multimedia de WebView2 y un perfil temporal independiente del inicio de sesión. El chat no inicia el reproductor al desplazarse. Los archivos recibidos no se usan como página del reproductor. El visor de código muestra el texto sin ejecutar etiquetas ni scripts y admite hasta 1 MiB, en UTF-8 o UTF-16 con marca de orden.

Se reconocen, entre otros, MP3, Ogg, Opus, WAV, FLAC, M4A, AAC, WebM, MP4, MOV y OGV. La reproducción depende del códec que admita el equipo. Si el reproductor no puede abrir el archivo, **Descargar** sigue disponible.

**Descargar** permite elegir una carpeta y un nombre nuevo. El guardado requiere un destino que permita la marca de procedencia de Internet de Windows, como NTFS. Si el archivo ya existe, elige otro nombre. Para ejecutables y scripts se sugiere el sufijo adicional `.download`. La aplicación no abre automáticamente el archivo guardado.

## Implementación y límites

- La detección distingue un vídeo de una imagen incluso si ambos tienen ancho y alto. El original se conserva por separado de las vistas previas. Se reconocen también archivos en componentes de mensajes y en reenvíos.
- La descarga usa el CDN de Discord sin enviar las credenciales de la cuenta. Se escribe por bloques de 64 KiB en un archivo parcial y se comprueba el tamaño antes de publicar el nombre de destino. El límite es 1 GiB para un tamaño conocido y 128 MiB si ni los metadatos ni la respuesta indican el tamaño.
- Un archivo se puede guardar al mismo tiempo que se prepara o reproduce otro. El cierre del reproductor solicita la limpieza de su copia temporal. Un cambio de cuenta o una revocación de lectura conocida cancela la operación. Si el enlace caduca, **Actualizar enlace** solicita una nueva dirección para el mismo mensaje y adjunto.
- La reproducción puede aumentar el consumo de memoria mientras la ventana esté abierta. No se midió la RAM en una llamada real. El límite de descarga se refiere al archivo en disco.

## Comprobaciones

Pasaron 1.239 pruebas automatizadas y se omitieron 12. Se comprobaron la clasificación y las tarjetas en ambos estilos, la resolución de originales y componentes, las firmas multimedia, la gestión de nombres y los archivos parciales, la cancelación y la separación entre archivos recibidos y la página del reproductor. Se verificaron la compilación de producción, los destinos de Rust, el paquete y la descarga publicada.

Queda pendiente la prueba con adjuntos reales de Discord y la reproducción audiovisual en el equipo del usuario. No se inició una sesión, no se usaron dispositivos y no se ejecutó el instalador.
