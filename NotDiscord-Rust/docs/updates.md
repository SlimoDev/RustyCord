# Versiones e instalación de NotDiscord

El actualizador ofrece [NotDiscord 0.33.0 para Windows x64](https://github.com/SlimoDev/RustyCord/releases/tag/NotDiscord-v0.33.0). El [acta de publicación](../evidence/publication-0.33.0.json) registra el tamaño y el SHA-256 verificados antes de anunciar el instalador.

Esta entrega actualiza sólo **NotDiscord estándar**. NotDiscord+ conserva su rama,
ejecutable y accesos directos anteriores; todavía no participa en el actualizador
ni en la configuración y exclusión bidireccionales nuevas.

0.33.0 añade **Ajustes → Perfiles** en ambos estilos. También puedes entrar desde **Ver mi perfil → Editar perfil**. Previsualiza el nombre visible, los pronombres, el avatar, el banner y su color. Recorta imágenes estáticas PNG, JPEG o WebP. La subida de un banner requiere Nitro. El estado y la biografía se pueden guardar por separado. Para cambiar el nombre de usuario único, abre Discord desde el editor y confirma el cambio allí.

0.32.0 muestra **En voz** junto al estado de tus amigos cuando están en un canal visible de un servidor en común. El selector de GIF intenta recuperar miniaturas y animaciones con enlaces alternativos del mismo GIF. En Recientes puedes usar **Actualizar enlaces**. Durante una llamada, NotDiscord pide a Windows que evite el reposo automático por inactividad y permite el bloqueo de pantalla. Si el equipo entra en suspensión, intenta recuperar la llamada al despertar.

0.31.0 vuelve a ofrecer **Mostrar** cuando otra persona deja de compartir pantalla y vuelve a hacerlo. Puedes leer y enviar mensajes mientras se recupera el visor si el chat sigue conectado. Si se pierde la conexión del chat, **Reintentar conexión** se habilita al finalizar la espera sin depender del cierre del visor. Si abres el servidor de la llamada, se muestra su chat por defecto. Si eliges otro canal, se recuerda durante esa llamada. Pulsa **Volver** en el panel inferior para volver a su chat.

0.30.0 añade **Descargar** a los archivos adjuntos en ambos estilos. Elige **Reproducir** para ver vídeos o escuchar audios compatibles en una ventana de NotDiscord. Puedes leer texto y revisar el código de un HTML sin ejecutar scripts. Consulta los [formatos y límites](adjuntos-0.30.0.md).

0.29.0 incorpora el **Panel de sonidos** en los controles de llamada de ambos estilos. Pulsa el icono de ondas para buscar, escuchar en privado, marcar favoritos o enviar un efecto. El volumen del panel solo afecta a lo que oyes. Con permisos puedes administrar los sonidos del servidor de la llamada. La entrada en frío ahora distingue el tiempo de inicio del motor de cada paso de configuración y conserva la solicitud de voz si falla una vista previa. Consulta las [pruebas y límites](voz-sonidos-0.29.0.md).

0.28.1 permite reproducir GIF en vídeo de mayor resolución o duración. Ajusta el tamaño y la cantidad de fotogramas guardados sin acelerar el vídeo. La caché de fotogramas sigue limitada a 8 MiB, o 2 MiB al pasar el ratón por el selector.

0.28.0 mejora la reproducción de GIF en el chat, el visor y el selector. Si una URL devuelve HTTP 403, se prueban otras variantes declaradas para el mismo GIF. Windows puede reproducir las versiones MP4 H.264 compatibles sin sonido mediante Media Foundation. Si el proveedor deniega todas las variantes, se mantiene la vista previa disponible.

0.27.0 recupera el envío de voz y pantalla cuando los contadores de paquetes se detienen con una fuente activa. Comprueba que la ventana y el proceso sigan siendo los mismos antes de volver a compartir.

0.26.1 corrige la recepción de pantallas cuando el aviso de audio llega antes que el vídeo o cambia durante la transmisión.

0.26.0 corrige el audio de pantalla compartida, la detección del inicio de la voz, el envío con Enter y la selección de animaciones de Tenor y GIPHY.

0.25.0 corrige la entrada a servidores de voz con ruta numérica, unifica el indicador de voz y permite configurar la entrada y salida desde Ajustes y los controles inferiores. Consulta el [informe de pruebas](llamadas-0.25.0.md).

0.24.0 corrige una expulsión al cambiar el audio durante la entrada en llamadas e incorpora recuperación si se agota la espera del cifrado. Consulta el [informe de pruebas y límites](llamadas-0.24.0.md).

0.23.0 corrige los deslizadores de Ajustes y muestra banners de perfil y vistas estáticas de stickers Lottie. Consulta el [informe de pruebas](interfaz-0.23.0.md).

0.22.1 recupera el diseño clásico con avatares para los chats que usaban el formato compacto anterior. Consulta la [comparación visual](avatares-0.22.1.md).

0.22.0 estabiliza la escala al arrastrar y cambiar de estilo, conserva la posición dentro de una foto y amplía el selector de stickers. Consulta el [informe con capturas y mediciones](ajustes-0.22.0.md).

0.21.0 mide por actividad cuánto dura el consumo elevado y cuándo vuelve al nivel previo. Optimiza los GIF grandes, el vídeo y las listas de servidores. Consulta el [informe con capturas y mediciones](rendimiento-0.21.0.md).

0.20.0 permite elegir entre Simplificado y Discord, ajustar la densidad y la separación de mensajes y previsualizar GIF. Optimiza el historial y limita la reproducción a las vistas visibles. Consulta el [informe con capturas y mediciones](interfaz-0.20.0.md).

0.19.0 añade el panel Rendimiento, informes locales opcionales, reutilización de memoria para vídeo y emojis ligeros en llamadas. Consulta el [informe con capturas y mediciones](rendimiento-0.19.0.md).

0.18.0 reserva la negrita para chats sin leer, muestra las menciones por nombre, amplía los perfiles de juegos y mejora los controles y avisos de llamada. Consulta el [informe con imágenes y mediciones](juegos-0.18.0.md).

0.17.0 reorganiza la interfaz, permite cerrar a la bandeja de Windows y añade un selector para enviar stickers. Consulta el [informe con imágenes y mediciones](interfaz-0.17.0.md).

0.16.0 mejora el selector y la reproducción de GIF, los nombres, los stickers, la ficha de juegos y el botón de actualización. La [comparación y las mediciones](personalizacion-0.16.0.md) explican el alcance y las limitaciones.

0.15.0 sincroniza automáticamente las llamadas de privados y grupos, facilita volver a una llamada activa y adapta el historial al criterio de Discord. La [nota de versión con capturas](llamadas-0.15.0.md) explica las pruebas y sus límites.

0.14.0 es una actualización **Mediana** desde 0.13.0. Corrige el botón de reintento, la recuperación manual de una llamada detenida y el historial de la conversación visible durante un corte. El selector de cámara y pantalla sólo acepta elecciones vigentes de la llamada que lo abrió. El [plan de reconexión y llamadas](plan-reconexion-llamadas-chats-2026-12-02.md) recoge los recorridos y sus límites de verificación.

0.13.0 es una actualización **Mediana** desde 0.12.0, documentada en la
[nota de modularización y estabilidad](modularizacion-llamadas-0.13.0.md).
Setup está publicado y verificado en GitHub, sin ejecutarlo; el manifiesto compilado
conserva `release: null`. El anuncio del actualizador se realiza después de
verificar la release y su asset; el [acta](../evidence/publication-0.13.0.json)
vincula la etiqueta con las fuentes y los hashes. Las causas físicas de los cortes y C5 siguen
abiertas; los ensayos sintéticos no equivalen a llamadas reales prolongadas.

0.12.0 es una actualización **Mediana publicada** desde 0.11.0, documentada en la
[nota de implementación](llamadas-presencia-navegacion-0.12.0.md). Su instalador
se verificó en GitHub por nombre, estado, tamaño y SHA-256. El manifiesto remoto
anuncia el asset después de esa verificación; el compilado y el incluido en Setup
conservan `release: null`. La [evidencia de publicación](../evidence/publication-0.12.0.json)
identifica fuentes y artefactos. No se ejecutó Setup. La causa física del micrófono
y la audibilidad remota continúan pendientes de confirmación.

El formato de distribución de 0.11.0 es exclusivamente el instalador
**NotDiscord-Setup-0.11.0.exe**. No se publica una edición portable de esta versión.
La instalación permite elegir una carpeta y, por defecto, utiliza Programs del
usuario para no requerir elevación. Una ruta protegida necesita el consentimiento
normal de Windows; el actualizador no intenta eludir UAC.

0.11.0 es una actualización Mediana desde 0.10.1 de llamadas privadas, presencia,
cabecera de vídeo y regreso del registro RAM. La [nota de entrega](entrega-local-0.11.0.md)
identifica las fuentes y los hashes verificados en GitHub. El incidente del micrófono
físico al publicar vídeo sigue pendiente de reproducción; no se anuncia como corregido.

0.10.1 fue una actualización Pequeña desde 0.10.0. La
[corrección de carga inicial](startup-catalog-0.10.1.md) documenta la regresión
de catálogos vacíos, la espera hasta la sincronización y el estado de verificación.
La disponibilidad remota del instalador y sus hashes se anuncian mediante
`version.json` después de verificar la publicación; el nombre del artefacto no
acredita por sí solo que ya esté disponible.

0.10.0 fue una actualización Mediana desde 0.9.0. El
[plan y estado de la tanda](plan-conexion-envios-adjuntos-ui-2026-10-31.md)
documenta la recuperación conservadora de conexión, los envíos, adjuntos y
ajustes de interfaz de esa entrega.

version.json utiliza schema 2, variant standard y branch NotDiscord. La aplicación
consulta ese archivo en la rama NotDiscord de SlimoDev/RustyCord mediante la API
pública de GitHub, sin cuenta ni credenciales. La correspondencia futura de Plus
sería variant plus / branch codex/notdiscord-plus; no se publica ni modifica Plus
en esta entrega. La versión instalada aparece en el título y se compara mediante
precedencia SemVer, incluidos prereleases numéricos.

La consulta se realiza fuera del hilo de interfaz, cinco segundos después de
abrir una ejecución normal y luego cada seis horas. Los previews no consultan.
El menú de usuario conserva «Buscar actualizaciones» para consultar manualmente.
La fila de Actualizar, su separador y el espacio que reserva se ocultan hasta
confirmar una versión más reciente con instalador válido. Ambas listas laterales
utilizan la misma condición para recuperar ese espacio. Una consulta inicial,
estar al día, un error sin actualización conocida o un paquete aún no publicado
no muestran esa fila.

Una vez confirmada la actualización, se conservan la fila, su progreso y el
control ↻ durante la descarga, preparación o reintento; desaparecen si una nueva
consulta confirma que ya no hay actualización. No hay avisos repetidos sobre la
misma versión. La entrega anterior de 0.3.2 a 0.4.0 reunió el ajuste del panel y las mejoras
de mensajes, Markdown y seguimiento del historial: se clasificó como Mediana por
elección explícita del usuario.
El criterio de versiones está en [el plan de skills](plan-skills.md).

En 0.4.1 se corrige el subrayado de controles con resaltado. Es una entrega
Pequeña (cambio menor) por elección del usuario. Su instalador se genera y
publica para actualizar después desde NotDiscord; la preparación de la entrega
conserva la instalación y los accesos directos del equipo.

La aplicación descarga Setup ya compilado y verificado. Subir código fuente
no cambia la aplicación instalada. Este repositorio no contiene actualmente un
workflow de CI que produzca el instalador: la compilación de desarrollo y el
payload temporal siguen siendo necesarios. Un futuro CI autorizado podría
producir esos mismos artefactos y evitar repetir esa compilación local.

El manifiesto con instalador tiene esta estructura ilustrativa para 0.10.1;
los hashes y el tamaño de ejemplo no son datos de una publicación verificada:

    {
      "schema": 2,
      "variant": "standard",
      "branch": "NotDiscord",
      "version": "0.10.1",
      "release": {
        "kind": "installer",
        "tag": "NotDiscord-v0.10.1",
        "url": "https://github.com/SlimoDev/RustyCord/releases/download/NotDiscord-v0.10.1/NotDiscord-Setup-0.10.1.exe",
        "sha256": "<SHA-256 del Setup.exe>",
        "bytes": 123,
        "executable_sha256": "<SHA-256 del NotDiscord.exe que instala>"
      }
    }

release null significa que el instalador todavía no está publicado. Los
manifiestos de esquema 1 se leen sólo para conocer su versión: este actualizador
no descarga sus ZIP. El cliente 0.3.0 antiguo no entiende el esquema 2 y necesita
la primera instalación manual del nuevo Setup.exe; las versiones instaladas con
este mecanismo podrán usar Actualizar en adelante.

Al pulsar Actualizar se descarga y valida el instalador HTTPS de la variante
correcta. Se comprueban origen de GitHub, tamaño, SHA-256 y formato de ejecutable.
La preparación se guarda en
%LOCALAPPDATA%\NotDiscord\updates\<identificador>, que es escribible aunque el
programa esté instalado en una carpeta protegida. No se ejecuta código remoto
antes de la acción explícita del usuario.

El helper incorporado al binario reserva Admission, confirma que está preparado
y espera el cierre ordenado del cliente. Si no pueden guardarse las preferencias,
el cliente cancela la entrega y permanece abierto; el helper libera las reservas.
Tras la salida, se entrega Owner al instalador mediante un lease validado, mientras
el helper conserva Admission. Inno Setup mantiene Owner durante los cambios y su
restauración, por lo que un fallo del helper no deja los archivos sin coordinación.

El instalador se ejecuta silenciosamente sobre la misma carpeta mediante /DIR.
Se conserva el ámbito de una instalación registrada (usuario o equipo); solicitar
elevación para escribir no convierte por sí solo una instalación de usuario en
instalación para todo el equipo. Setup no fuerza el cierre de otras aplicaciones.
Su modo de actualización no abre el cliente por su cuenta: el helper comprueba
el SHA-256 del ejecutable y el manifiesto instalados, libera la coordinación y
vuelve a abrir la misma ruta con los mismos argumentos. Configuración y sesión
continúan en su almacenamiento existente. Si falla la instalación, se muestra
el error y sólo se reabre la versión anterior automáticamente si sus componentes
de ejecución siguen idénticos. Los registros permanecen en la carpeta de preparación.

Para preparar la publicación, después de compilar el cliente y el instalador:

    .\prepare-update-release.ps1 -Installer 'dist\NotDiscord-Setup-0.10.1.exe' -Executable 'ruta-del-payload\NotDiscord.exe' -Destination 'ruta-nueva\version.json'

El script únicamente lee los ejecutables compilados y escribe el manifiesto; no
ejecuta, sube o publica nada, ni crea un ZIP. Se publica el Setup.exe como asset de
NotDiscord-v0.10.1 y después el manifiesto generado en la rama NotDiscord. Primero
se compila con release null, se empaqueta y se calculan los hashes; el manifiesto
con el hash del instalador no se vuelve a incluir en ese mismo instalador, evitando
un ciclo de hashes. Los hashes verifican integridad respecto de la publicación;
no sustituyen la confianza en quienes pueden publicar en el repositorio.

La preparación de la entrega no ejecuta el instalador ni el cliente. Las
comprobaciones de esta corrección figuran en su [nota](startup-catalog-0.10.1.md)
y las de 0.10.0 en su plan; compilación, revisión estática y
pruebas sintéticas no verifican instalación, UAC, cierre o reinicio reales.
El comportamiento funcional con Discord real queda pendiente de confirmación
del usuario.

## Endurecimiento de 0.5.0

El paquete consume un runtime preparado en staging nuevo y con inventario
permitido de archivos, tamaños y SHA-256. La verificación del paquete y la
compilación de Setup rechazan componentes inesperados o reparse points. La
preparación no decide la identidad del motor sólo por longitud de archivo.

Los nuevos staging del actualizador llevan marcador de propiedad y lease
abierto por cliente y helper. La retención limita a seis carpetas/2 GiB y retira
las que superan siete días cuando están inactivas; bajo presión retira primero
las propias más antiguas con al menos un minuto. Un staging activo o carpeta
ajena/legada no se borra, y si no hay espacio seguro la descarga se rechaza.
Sólo se retiran archivos de una lista plana conocida, sin borrado recursivo.

La política se aplica al código nuevo: las carpetas antiguas sin propiedad
reconstruible se conservan. La descarga de 0.5.0 desde un cliente anterior sigue
su helper anterior; no se cambia ese binario antes de instalar la entrega.

La [firma de manifiestos](update-signing-design.md) tiene un diseño de custodia,
rotación y recuperación pendiente de claves. Esta versión mantiene hashes y
HTTPS; no anuncia verificación de firmas ni protección completa ante compromiso
de publicación. No se creó una clave privada de producción en este trabajo.
