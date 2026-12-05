# NotDiscord 0.24.0 · Entrada y recuperación de llamadas

5 de diciembre de 2026 · Windows x64 · Edición estándar. Actualización mediana desde la 0.23.0 porque un error al entrar podía cerrar la voz en servidores, privados y grupos. [Descargar el instalador](https://github.com/SlimoDev/RustyCord/releases/tag/NotDiscord-v0.24.0) · [Verificación](../evidence/publication-0.24.0.json).

## Qué se pudo establecer

El aviso «No se pudo completar la operación multimedia» ocultaba la operación rechazada por el motor. También se usaba cuando una respuesta interna carecía de confirmación. Los diagnósticos de la versión anterior muestran que la conexión podía alcanzar la negociación de claves. No permiten determinar por qué terminó cada intento.

Se encontró una secuencia que podía provocar esa expulsión. La aplicación habilitaba silencio y ensordecimiento en cuanto conocía el canal. Si el usuario los cambiaba antes de que el motor tuviera una sesión y una conexión nativa, podía recibir un rechazo. El controlador cerraba la llamada para evitar que quedara abierto un micrófono que debía silenciarse. En los servidores, la primera revisión de permisos también podía enviar una actualización de voz redundante.

## Cambios

- Las preferencias de micrófono y sonido se conservan durante la entrada. El motor retiene el sonido y la transmisión hasta confirmar el estado de la sesión nueva. Ambos ajustes se envían juntos, en orden. Se cancela una activación pendiente que haya quedado obsoleta, incluida la de pulsar para hablar. Si no se puede confirmar un cambio de audio, la sesión se cierra por seguridad.
- Si la red se interrumpe antes de tener claves, el motor ya no conserva como reanudable una sesión que no puede reanudar. Si se agota la espera de claves después de establecer el transporte, la app puede solicitar una sesión nueva en el mismo canal. Se usa el presupuesto compartido de un solo intento, tras confirmar el cierre local y comprobar los permisos y la conexión general. No se repiten invitaciones. Esperar a solas no provoca este reintento.
- Se mantiene el cifrado DAVE obligatorio. Una clave rechazada o una versión de cifrado incompatible no se tratan como un simple retraso. El audio no se transmite sin cifrado confirmado.
- La dirección de voz admite tanto el formato habitual como la misma dirección con la versión 8 ya indicada. Se conservan las restricciones de dominios, rutas y parámetros. Se liberan las solicitudes de inventario de audio que el motor rechaza al iniciarse.
- El diagnóstico local distingue la preparación de audio, la respuesta del servidor, el transporte UDP, la preparación de claves y la categoría de los rechazos. Los campos nuevos usan valores predefinidos y excluyen credenciales, direcciones, nombres de dispositivos, conversaciones y audio.

## Verificación

Pasaron 1.171 pruebas automáticas del espacio de trabajo. Las 12 pruebas opcionales no se ejecutaron. Se repitieron 40 veces cinco pruebas de voz con un motor y un servidor simulados. Uno de los cinco escenarios comprueba por separado privado, grupo y servidor. Los otros verifican la confirmación temprana, la cancelación de pulsar para hablar, el cierre ante un resultado incierto y la recuperación acotada tras agotar la espera del cifrado.

Las comprobaciones iniciales requirieron dos ajustes de pruebas y permisos locales de Windows para archivos temporales, conexiones locales y canales IPC. La suite completa posterior terminó sin fallos. La compilación mantiene advertencias previas. Las pruebas del módulo nativo ejecutadas fuera de Electron no acreditan que el motor real pueda conectar.

Se comprobaron los destinos de compilación, la compilación optimizada, el paquete y la descarga pública. No se ejecutaron el instalador ni el cliente. No se usaron cuentas ni dispositivos. La conexión con Discord y el audio bidireccional en cada tipo de llamada siguen pendientes de validación real. Si falla, el aviso de esta versión y la hora aproximada permiten buscar el evento en el diagnóstico local sin compartir datos de la llamada.

[Protocolo de voz de Discord](https://docs.discord.com/developers/topics/voice-connections) · [Especificación de DAVE](https://daveprotocol.com/)
