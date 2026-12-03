# NotDiscord 0.18.0 · Juegos, llamadas y memoria

La versión estándar del 3 de diciembre de 2026 corrige la mención al escribir, amplía el perfil del juego y reorganiza los controles de llamada. Es una actualización mediana por las nuevas funciones de la interfaz. NotDiscord+ conserva su versión.

## Comparación visual

[Comparador local con diez capturas](juegos-0.18.0/comparar.html) · [Modo ligero](juegos-0.18.0/after/ligero.png) · [Ventana estrecha](juegos-0.18.0/after/juego-estrecho.png)

| Vista | 0.17.0 | 0.18.0 |
|---|---|---|
| Perfil de juego | [Miniatura y resumen](interfaz-0.17.0/after/juego.png) | [Portada, galería y detalles](juegos-0.18.0/after/juego.png) |
| Llamada de servidor con un chat privado abierto | [Controles sobre la lista](interfaz-0.17.0/after/voz.png) | [Franja del ancho de la cuenta](juegos-0.18.0/after/voz.png) |
| Mención | El editor mostraba el identificador | [Nombre en el editor e icono en el historial](juegos-0.18.0/after/borrador.png) |
| Llamada privada | Botones de texto que ocupaban toda la fila | [Cinco botones centrados](juegos-0.18.0/after/llamada.png) |

[Chat fijado sin leer](juegos-0.18.0/after/sin-leer.png) · [Después de leerlo](juegos-0.18.0/after/leido.png) · [Cuatro participantes](juegos-0.18.0/after/cuatro.png) · [Aviso de error](juegos-0.18.0/after/aviso.png)

Las imágenes provienen del código de la interfaz, renderizado sin ventana y con conversaciones ficticias. La muestra nueva usa imágenes y datos adicionales de [Doki Doki Literature Club!](https://store.steampowered.com/app/698780/Doki_Doki_Literature_Club/). La edición Plus es un juego distinto. Se conserva el identificador exacto elegido en el catálogo.

![Perfil del juego](juegos-0.18.0/after/juego.png)
![Controles de llamada](juegos-0.18.0/after/llamada.png)

## Cambios y límites

- En las listas de chats privados, grupos y canales, la negrita indica mensajes sin leer. La selección, el silencio, la chincheta y el estado de llamada se muestran por separado. Al actualizarse la lectura, el nombre vuelve al peso normal sin cambiar el tamaño ni el formato de los mensajes.
- El autocompletado insertaba el código de Discord literalmente. Ahora el borrador, la edición y la selección muestran el nombre. Al enviar o guardar se reconstruye el identificador. El historial abre la ficha desde el nombre o el icono.
- El resultado de búsqueda podía ocupar la caché de detalles e impedir la consulta completa. Ahora los resultados cortos conservan nombre, restricciones e icono. La apertura puede completar la ficha una vez por entrada vigente. Una sugerencia tardía no reemplaza la respuesta completa.
- La ficha antes ampliaba iconos de 64 píxeles. Ahora es opaca, ajusta la resolución al zoom y conserva la proporción sin ampliar imágenes por encima de su tamaño nativo. Usa portada, capturas, géneros, compañías, descripción localizada y recuentos de reseñas cuando están disponibles. En modo ligero se abre la galería con **Mostrar imágenes del juego**.
- El [cliente web público de Discord](https://discord.com/assets/web.0d6d00249545d040.js) distingue icono, portada, banner y capturas. Se contrastaron esas estructuras y las opciones de tamaño de imagen mediante análisis estático. Solo se muestran imágenes admitidas por las reglas de medios del cliente. Se conserva el texto original si falta la traducción. Las comunidades se limitan a los servidores conocidos. Añadir juegos al perfil y unirse a comunidades siguen disponibles en Discord.
- Micrófono, auriculares, pantalla, cámara y colgar tienen iconos, estados y descripciones accesibles. La franja lateral se extiende sobre la columna de servidores. La barra inferior desaparece. Las invitaciones ya atendidas no se repiten y los demás errores aparecen en un aviso superior que se puede cerrar.
- El cliente y el proceso multimedia comparten el nombre de producto y el identificador de aplicación. El proceso multimedia sigue siendo hijo del cliente. [Microsoft documenta la agrupación en la barra de tareas](https://learn.microsoft.com/en-us/windows/win32/shell/appids). Windows decide cómo presenta las filas del Administrador de tareas. Unificar el nombre no reduce por sí solo el uso de memoria.

## Rendimiento

Una captura previa muestra 122,1 MB en el cliente y 49,5 MB en el grupo multimedia. La suma es **171,6 MB**, con **28,4 MB** de margen hasta 200 MB. Es una lectura puntual y no se vuelven a sumar los hijos incluidos en la segunda fila. La imagen no permite confirmar un pico ni un promedio.

### Comparación aislada del chat

Cinco pares de procesos de prueba, alternando el orden de las versiones. Por fase se dibujaron 72 fotogramas a 1280 × 800 con emojis de color habilitados y se tomaron diez muestras con GetProcessMemoryInfo. La tabla muestra la mediana de las diferencias de cada par en MiB. [Medianas por ejecución](juegos-0.18.0/memoria.json).

| Escena | Memoria residente | Memoria privada comprometida |
|---|---:|---:|
| Texto | −0,06 | −0,03 |
| Emoji en mensaje | −0,14 | −0,15 |
| Seis nombres con emojis | +0,04 | +0,29 |
| Rotación de 24 nombres | −0,04 | −0,84 |

La variación residente por par estuvo entre −0,89 y +0,62 MiB. En memoria privada estuvo entre −3,36 y +2,27 MiB. Las cifras describen un ejecutable de pruebas sin GPU, ficha abierta, cuenta ni motor de voz. No demuestran el objetivo de 60–90 MB promedio, mínimos cercanos a 40 MB o el máximo de 200 MB en llamada y pantalla compartida.

### Carga intensiva sin dispositivos

Pruebas independientes con el binario de pruebas de la revisión definitiva. Se muestreó cada 250 ms el conjunto residente y la memoria privada comprometida. Los picos observados corresponden a recorridos distintos. No se deben sumar entre sí ni a la captura del Administrador de tareas.

| Escenario | Duración | Pico residente | Pico privado |
|---|---:|---:|---:|
| Imágenes, GIF y vídeo sintético, 22 ciclos | 94 s | 35,14 MiB | 18,46 MiB |
| Selector de emojis, 37 ciclos a cuatro tamaños hasta 192 px | 91 s | 174,17 MiB | 124,32 MiB |
| Primer uso de emojis de Windows, 10 fases | 32 s | 45,74 MiB | 27,73 MiB |

En cada uno de los 22 ciclos se vació el búfer de vídeo y el tamaño retenido de las texturas regresó al inicial. La prueba de emojis liberó el catálogo al cerrar el selector, respetó los 2 MiB de caché y verificó la liberación de las texturas al terminar. El pico de todo el proceso fue mucho mayor que esa caché. Por eso hay riesgo de exceder 200 MB si coincide una carga extrema de emojis con una llamada. El ensayo no atribuye todo el consumo a una biblioteca concreta.

### Experimento de resolución de emojis

Se repitieron 20 ciclos con el mismo conjunto de 36 emojis por ciclo y cuatro pasadas. La última pasó de 192 a 64 px en la variante B. El resto se mantuvo a 16, 32 y 64 px. Orden A, B, B, A, cada prueba en un proceso nuevo. Se modificó solo el ensayo, fuera del producto.

| Pico residente | A · hasta 192 px | B · hasta 64 px | Reducción |
|---|---:|---:|---:|
| Par 1 | 122,87 MiB | 73,09 MiB | 49,78 MiB |
| Par 2 | 115,64 MiB | 75,98 MiB | 39,66 MiB |

La variante B también puede reutilizar la imagen de la tercera pasada. El ahorro combina menos píxeles con más reutilización. La diferencia probablemente sea menor en chats que ya muestran los emojis a 16–48 px. La versión publicada conserva el límite actual porque reducirlo globalmente puede perjudicar la nitidez al ampliar.

### Presupuesto de la ficha

Una portada cuadrada de 384 px y una captura cuadrada de 768 px suman hasta **2,81 MiB** de píxeles RGBA por copia. Una captura 16∶9 de 768 × 432 ocupa 1,27 MiB. Se usa la caché de imágenes existente de 8 MiB. Solo se solicita la captura seleccionada y se conservan hasta cuatro enlaces. Al navegar, las imágenes anteriores pueden quedarse en caché. Hay memoria adicional transitoria durante la descarga, la decodificación y la carga a GPU. La búsqueda evita copiar galerías y el presupuesto de borradores incluye los datos de juegos en las respuestas.

### Siguientes optimizaciones por prioridad

1. Medir todos los procesos en reposo, voz y pantalla compartida durante 30 minutos y cinco minutos después de colgar. Registrar media, percentil 95 y pico de memoria privada residente. Separar el receptor de pantalla cuando esté activo y evitar sumar páginas compartidas dos veces.
2. Probar un modo ligero opcional durante la llamada que limite los emojis de la lista y el historial a 64 px y reserve la resolución completa para la vista ampliada. Medir la nitidez al 150 % y 200 % y el coste de volver a la calidad original.
3. Si el consumo tarda en bajar al dejar de ver vídeo, liberar antes los fotogramas retenidos y verificar el cierre del receptor inactivo. Un fotograma RGBA de 1920 × 1080 ocupa 7,91 MiB por copia. Revisar primero las copias redundantes ofrece más margen que reducir el tamaño de los iconos.
4. Si el pico coincide con la carga de medios, limitar las decodificaciones simultáneas durante la llamada y pausar GIF fuera de vista. Mantener intactos el audio y la resolución de la transmisión.
5. Si la media en reposo supera 90 MB, reducir gradualmente las cachés inactivas y comparar tiempo de reapertura, CPU y descargas. Evitar vaciar toda la memoria al minimizar porque puede provocar recargas y tirones.

## Comprobaciones

La revisión `d796dedc74dab7eb243be0f9c4adf15986332b6e` pasó 1.100 pruebas automáticas, incluidas las de lectura de chats fijados, silenciados y seleccionados, edición con IME, copia y deshacer, contenido de envío, restricciones, imágenes, invitaciones y distribución con zoom al 150 %. De las cinco pruebas optativas se ejecutaron tres de recursos sin conexión. Quedaron sin ejecutar WebView2 y el proceso multimedia real.

Se verificaron la compilación optimizada de Windows, el inventario y la identidad del paquete, el complemento multimedia, las diez capturas y los enlaces del comparador. El [comprobante de publicación](../evidence/publication-0.18.0.json) contiene la huella SHA-256 del instalador descargado de GitHub. Los controles de compilación conservan advertencias previas del repositorio.

No se inició el cliente ni el instalador, ni se usaron cuentas, invitaciones, micrófono, cámara o transmisiones reales. Queda pendiente observar la agrupación del Administrador de tareas, los datos devueltos para una cuenta y el consumo conjunto en una llamada prolongada.
