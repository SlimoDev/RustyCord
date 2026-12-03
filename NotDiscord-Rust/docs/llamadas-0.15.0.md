# NotDiscord 0.15.0 · Llamadas e historial

**3 de diciembre de 2026 · Variante estándar · Actualización mediana.** Primera tanda del plan de personalización. Base 0.14.0, revisión `62e61c61`. El cambio en la reconexión y la navegación justifica una versión mediana. Fuentes de la compilación `396090eb82031156b5f573ac536f012b32ded161`.

## Qué cambia

- Desaparece **Actualizar llamada** de los privados y grupos. También se elimina la acción interna que la tarjeta y los errores podían exigir. Un evento vigente basta para conocer el estado. Si no lo hay, se permite una lectura pasiva por conversación y sesión, sólo para la vista seleccionada después de sincronizarse. Una sesión nueva permite una lectura nueva. Reanudar la anterior conserva su presupuesto. El silencio y el repintado no disparan consultas periódicas.
- **Volver a la llamada** muestra la llamada que sigue conectada. **Reconectar voz** sirve para recuperar una sesión de voz detenida. **Reintentar conexión** sigue actuando sobre la conexión general. Se puede abrir un privado desde una llamada de servidor aunque no se conozca todavía el estado de las llamadas del privado.
- En el historial, las llamadas de voz y las que tuvieron cámara comparten el teléfono. Se muestran las llamadas perdidas y la duración disponible. **Unirse** sólo aparece en el registro vigente de la misma conversación si todavía no estás en ella. La unión pasa por el mismo control de instancia y doble clic que la tarjeta. Nunca se inicia otra llamada desde un registro antiguo.
- Un listado parcial o ilegible de participantes no prueba una llamada perdida. Un cambio de contenido o una fecha de fin nula tardía no reabren un registro terminado. No se almacena un índice local de cámaras.

## Por qué no hay una etiqueta permanente de vídeo

La decisión de esta tanda sustituye la marca de vídeo propuesta en la planificación. El objetivo es seguir el comportamiento del chat de Discord. La [estructura oficial del mensaje de llamada](https://docs.discord.com/developers/resources/message#message-call-object) documenta participantes y fecha de fin. [El estado de voz en directo](https://docs.discord.com/developers/resources/voice#voice-state-object) distingue cámara y emisión.

Se comprobó además el código público del cliente web obtenido desde [Discord](https://discord.com/app), sin iniciar sesión ni ejecutar sus scripts. Las conclusiones describen el código inspeccionado, no todas las plataformas o versiones de Discord.

| Artefacto | Comprobación estática |
|---|---|
| [Código de mensajes](https://discord.com/assets/web.0d6d00249545d040.js) | El módulo 432005 usa el mismo conversor al crear y editar. Obtiene participantes, fin y duración. El módulo 779014 utiliza la participación para el resumen. |
| [Vista de chat](https://discord.com/assets/752f414ec32063c5.js) | El módulo 115115 comprueba la actividad por canal e ID de mensaje y la participación del usuario. La vista elige entre dos iconos según si se perdió la llamada, con o sin duración. Ofrece unirse cuando la llamada está activa y la persona está fuera. La cámara no interviene en esa decisión. |

SHA-256 del código de mensajes, `e04353d36183b2a77b087cf3d39ee813f5c3a1bf2ae8d859373b0dceb0170128`. SHA-256 de la vista de chat, `279078bb665552f73b5327de7b17d4985aca61f5af95f4fada9c391f5dd42df5`.

**Trazabilidad de REA.** Evidencia estática `ev_82a510768b3184cb3641ff3f884bc5238a2602bd83e3dc0bf645766781716107`. Se analizaron la vista de chat íntegra y los dos métodos del paquete principal en un contenedor sintáctico, sin ejecutarlos. Los rangos originales empiezan en los bytes 8 562 158 y 12 507 873 y miden 5 290 y 5 897 bytes. La lectura de las ramas se contrastó con los originales. El grafo de dependencias es parcial. No se redistribuye código de Discord.

## Capturas del código de la aplicación

Los nombres, las conversaciones y los estados son ficticios. Se dibujaron con egui por software a 1 280 × 800. Las imágenes muestran la implementación y no dependen de una cuenta.

| Vista | Capturas |
|---|---|
| Privado durante una llamada de servidor | [0.14.0](llamadas-0.15.0/voz-0.14.png) · [0.15.0](llamadas-0.15.0/voz.png) |
| Registros normales y perdidos | [Historial](llamadas-0.15.0/historial.png) |
| Unión desde un registro vigente | [Llamada activa](llamadas-0.15.0/activa.png) |

## Límites y siguientes tandas

Si Discord no entrega un estado fiable, se conserva la incertidumbre. Sin fecha de fin, sólo se infiere una llamada perdida si se puede confirmar que está inactiva y que la lista de participantes es completa. Si un cierre y una apertura siguientes no traen una identidad que permita relacionarlos, el orden de eventos por sí solo no siempre distingue un aviso demorado de una llamada nueva.

La causa física de los cortes del participante local a partir de 15 minutos sigue abierta. Quedan pendientes las medidas de memoria de uso real, las interfaces y el color, el botón único del actualizador, la bandeja, los adornos, stickers y fichas de juegos. No se modifica NotDiscord+.

## Verificación de esta tanda

- Suite Rust sin conexión de las tres bibliotecas, con red local simulada. **1 052 pruebas aprobadas, ninguna fallida y 5 excluidas de forma predeterminada**. Corresponden 810 a la aplicación, 183 al núcleo y 59 al complemento multimedia. Las cinco excluidas requieren WebView2, el host multimedia o mediciones prolongadas con configuración propia.
- Otros **240 resultados correctos** al repetir diez veces 24 casos de observación, reconexión, navegación, unión, historial y espaciado. Se comprobaron límites, sesión nueva, reanudación, resultado tardío, ausencia de medios, botones duplicados por doble clic y conservación de la conversación.
- Reloj virtual a los 14 min 50 s, 15, 16, 45 y 60 min. Veinte combinaciones con sólo voz, cámara, pantalla o ambas. Se comprobó el control sin fallo y una pérdida simulada del latido de voz con un solo intento y vencimiento. No se transmitió audio ni vídeo durante una hora.
- Revisión de espacios con `git diff --check`, comprobación de todos los destinos y compilación del workspace con `--release --locked --offline`. Persisten advertencias de compilación. Comparador validado con cuatro vistas.
- Instalador de Windows x64 verificado sin ejecutarlo. El [acta de publicación](../evidence/publication-0.15.0.json) identifica el paquete, la descarga y los hashes. El manifiesto se anuncia sólo tras validar el archivo publicado.

[Comparar las cuatro capturas sin conexión](llamadas-0.15.0/comparar.html) · [Descargar NotDiscord 0.15.0](https://github.com/SlimoDev/RustyCord/releases/tag/NotDiscord-v0.15.0)
