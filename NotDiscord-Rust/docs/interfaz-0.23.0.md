# NotDiscord 0.23.0 · Ajustes, banners y stickers

[Descargar para Windows x64](https://github.com/SlimoDev/RustyCord/releases/tag/NotDiscord-v0.23.0) · [Verificación del instalador](../evidence/publication-0.23.0.json)

Actualización mediana de NotDiscord estándar. Reúne la corrección del ratón y el soporte de imágenes de perfil y de stickers vectoriales. Conserva la presentación clásica del chat. La compilación preliminar 0.22.2 no se publicó.

## Deslizadores

Ambos controles recuerdan la pulsación sobre la barra visible y siguen el movimiento hasta soltar el botón principal. Cada uno distingue la barra de su campo numérico. La posición se calcula dentro del diálogo, incluso si la interfaz cambia de escala detrás. Al perder el foco se descarta el zoom pendiente.

- **Escala de interfaz** desplaza el círculo y muestra el porcentaje durante el arrastre. Al soltar cambia la escala del resto de la aplicación. Ajustes mantiene su tamaño mientras está abierto para que los controles no se desplacen bajo el ratón.
- **Texto de mensajes** mueve el círculo y ajusta el texto entre 14 y 22 puntos.
- **Guardar cambios** conserva las preferencias. **Cancelar** devuelve los valores de apertura. **Ctrl+0** restaura la escala normal.

### Comprobación del arrastre

En la prueba previa, cuando Windows indicaba que la ventana estaba activa y el indicador de foco de entrada aparecía desactualizado, la escala no aceptaba el arrastre. Con ambos indicadores activos sí funcionaba. También se simuló la pérdida de la respuesta de arrastre entre redibujados. No se determinó cuál de esas situaciones, si alguna, ocurrió en el equipo del usuario.

Las [pruebas de ratón](../crates/app/src/ui/appearance/slider_tests.rs) dibujan el diálogo sobre una ventana con datos de ejemplo. Cubren ambos estilos, distintas escalas iniciales, densidades de pantalla del 100 % y 150 %, movimiento intercalado con pausas y cambios de foco. Comprueban la posición dibujada del círculo, el valor durante el arrastre, el resultado al soltar y los clics rápidos. Un arrastre iniciado fuera de la barra no debe aplicar zoom. Se conservan las pruebas de ambos extremos, el teclado, Guardar, Cancelar y Restablecer.

## Banners

El perfil y el lateral de mensajes directos mostraban un degradado incluso cuando la respuesta del perfil incluía un banner. Se usan los datos que ya recibe el cliente para elegir el banner de servidor, si corresponde al servidor abierto, o el global en los demás casos. Se comprueban la identidad del perfil y el identificador de la imagen. Si falta la imagen se usa el color del perfil o el degradado.

La vista previa estática se solicita cuando la cabecera es visible. Usa 256 píxeles en modo ligero y hasta 512 en el normal. Mantiene las proporciones mediante un recorte central. Se puede ampliar a petición del usuario. Si la descarga falla, **Reintentar** muestra el motivo al pasar el ratón. El ancho del perfil se limita al espacio disponible para mantener visibles esos controles.

## Stickers

El selector ya enumeraba los stickers Lottie por nombre. Como son dibujos vectoriales descritos por un archivo JSON, la ruta de imágenes de mapa de bits no producía miniaturas. La nueva ruta genera una pose estática a 64 píxeles en el selector y a 128 en el historial. Reutiliza una miniatura de chat si está en memoria. Los permisos de envío de packs y servidores siguen igual.

La carga se limita a los elementos visibles. El selector conserva hasta 16 miniaturas dedicadas y descarga una a la vez. Si falla, selecciona el sticker y pulsa **Reintentar miniatura**. No se introduce un bucle de reintentos. El archivo temporal se elimina tras la preparación.

El renderizador vectorial no reproduce animaciones y omite los efectos de posprocesamiento. Si el comienzo es transparente, prueba un número acotado de posiciones. Los archivos demasiado complejos, las expresiones y los recursos externos no se representan. Algunos stickers pueden diferir del original o seguir apareciendo por nombre. El tamaño máximo del archivo es 512 KiB. Se incluyen los avisos de las dependencias en el instalador.

## Mediciones y pruebas

Se midió el renderizador optimizado en un proceso aislado de Windows x64. Cada proceso alternó los tres archivos públicos locales y descartó el resultado tras cada lectura. Tres procesos por tamaño, con 60 renderizados cada uno, dieron 360 muestras de tiempo. Las cifras de la tabla son medianas de los resultados de los tres procesos. La comparación de RAM toma el estado del mismo proceso antes de comenzar como base.

| Tamaño | Mediana por imagen (ms) | P95 (ms) | Aumento máximo observado de RAM privada (MiB) | Aumento al terminar (MiB) |
|---|---:|---:|---:|---:|
| 64 × 64 | 19,06 | 21,79 | 20,91 | 1,61 |
| 128 × 128 | 19,92 | 21,92 | 19,32 | 1,36 |

La RAM se muestreó desde otro proceso. Los picos breves pueden quedar entre muestras. El tiempo incluye leer el JSON local, validarlo y calcular los píxeles. Excluye la red, el dibujo y la GPU. En el cliente, la preparación se hace fuera del hilo que dibuja la interfaz.

El coste temporal de leer los vectores supera al de conservar la miniatura. Los píxeles RGBA de una imagen de 64 × 64 son 16 KiB y los de una de 128 × 128, 64 KiB. El límite de 16 miniaturas dedicadas al selector equivale a 256 KiB de píxeles, excluyendo la memoria temporal, las imágenes del chat, los metadatos y cualquier copia en GPU. Los 200 MB siguen siendo una referencia orientativa.

Pasaron **1.161 pruebas automáticas**. Se comprobaron la carga del banner global y de servidor, el color alternativo, su recorte y ampliación, la ausencia de descargas cuando el perfil no es visible y la captura del ratón en ambos estilos. Se descargaron sin credenciales los stickers públicos Happy, Sad y Wink del pack Mallow The Rascal. Se revisaron los PNG resultantes. Las fotos de perfil utilizadas en las pruebas son ficticias.

Se comprobaron el paquete y el SHA-256 de la descarga pública. No se ejecutó el instalador ni se abrió el cliente con cuenta, ratón físico, micrófono o cámara. No se midió la memoria del cliente en llamadas reales. NotDiscord+ permanece sin cambios.

[Discord · Formato de imágenes](https://docs.discord.com/developers/reference#image-formatting) · [Discord · Formatos de sticker](https://docs.discord.com/developers/resources/sticker#sticker-object-sticker-format-types) · [rasterlottie 0.2.4](https://docs.rs/rasterlottie/0.2.4/rasterlottie/)
