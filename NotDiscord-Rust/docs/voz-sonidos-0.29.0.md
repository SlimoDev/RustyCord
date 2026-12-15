# Voz y panel de sonidos en 0.29.0

Actualización mediana de NotDiscord estándar para Windows x64. La petición de incorporar el panel amplió la corrección del primer intento de llamada. Las fuentes del binario se identifican en el [acta de publicación](../evidence/publication-0.29.0.json).

## Primer intento al abrir la aplicación

El síntoma comunicado es que la primera llamada se queda conectando y termina con un error. Los registros locales consultados sí mostraban una primera conexión con cifrado. No se dispone del diagnóstico del intento fallido de la persona que lo reportó.

El controlador podía agotar su espera de 20 segundos mientras el proceso de voz seguía dentro de sus plazos. Ahora vigila el arranque y cada orden de configuración por separado. El inicio tiene hasta 25 segundos y cada una de las tres órdenes hasta 35 segundos, con 5 segundos de margen de coordinación y un máximo global de 135 segundos. Un fallo explícito termina antes. El usuario puede cancelar la preparación.

Un error al iniciar la vista previa ya no elimina la solicitud de llamada pendiente. Si la sesión con Discord se pierde antes de pedir la entrada al canal, se descarta el intento sin llamar a nadie ni solicitar la salida de un canal al que no se llegó a entrar. Tras un fallo local transitorio se vuelve a comprobar la disponibilidad del motor.

## Usar el panel

1. En una llamada conectada, pulsa el icono de ondas. Los dos estilos incluyen acceso desde los controles de la llamada y la zona lateral.
2. Elige el catálogo de Discord, el del servidor de la llamada o el de otro servidor. La búsqueda y los favoritos se aplican al catálogo que estás consultando. Los favoritos se guardan por cuenta.
3. Usa la vista previa para escuchar el efecto en tu equipo. Para compartirlo, selecciona el sonido y pulsa **Enviar a la llamada**. El envío se intenta una sola vez. Si Discord no confirma, comprueba el resultado antes de repetir.
4. El volumen local y el silencio afectan a la reproducción en tu equipo. El editor del servidor cambia el volumen del sonido para todos. Añadir, modificar y eliminar requieren los permisos correspondientes. Para subir un archivo se admiten MP3 y Ogg/Vorbis locales de hasta 512 KiB y 5,2 segundos.

La reproducción usa la salida predeterminada de Windows. El efecto más reciente sustituye al anterior. Se mantiene una caché en memoria de hasta 16 clips y 2 MiB de audio decodificado por llamada. No incluye los búferes temporales de reproducción ni el resto del cliente. Se ignoran los eventos de otros canales y se cancela el audio pendiente al desconectar.

Discord decide si cada sonido se puede enviar, en particular los externos y los de llamadas privadas. Consulta [sonidos de Discord](https://docs.discord.com/developers/resources/soundboard), [permisos de voz](https://docs.discord.com/developers/topics/permissions) y [eventos de efectos de voz](https://docs.discord.com/developers/events/gateway-events#voice-channel-effect-send).

## Evidencia y validación pendiente

- 1.227 pruebas aprobadas y 12 omitidas en el espacio de trabajo. Pruebas sintéticas de arranque lento, cancelación, preparación simultánea, pérdida de sesión, solicitud única para servidores, privados y grupos, permisos, edición, límites de audio, caché, eventos atrasados y navegación.
- Una primera ejecución falló en la simulación local de tráfico continuo. El fallo se repitió en 5 de 10 intentos aislados. Se ajustó el generador de prueba para ceder el hilo cada ocho envíos sin cambiar los plazos del cliente ni las comprobaciones. Pasaron 25 repeticiones y las 208 pruebas del núcleo con ese ajuste.
- Comprobaciones de entrega mediante compilación MSVC x64, revisión de destinos, verificación del paquete y comparación del instalador descargado con el SHA-256 local.
- Pendiente de prueba real en dos equipos. Abrir la aplicación desde cero, entrar en voz sin abrir los ajustes y verificar comunicación bidireccional. Repetir en privado, grupo y servidor. Verificar la vista previa en un solo equipo, el envío a ambos y el silencio local. Para validar la administración usar únicamente un servidor de pruebas con permiso y un archivo propio. No se inició sesión ni se usaron dispositivos o el instalador durante estas comprobaciones.
