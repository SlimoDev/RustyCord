# NotDiscord 0.25.0 · Conexión, actividad de voz y ajustes de audio

Edición estándar de Windows x64, 5 de diciembre de 2026. Revisión compilada `ecb8180c4328a3be35d58fba726b962617bc25c7`.

## Cómo cambiar el audio

Abre el engranaje y selecciona **Voz y vídeo → Audio**. También puedes pulsar la flecha junto al micrófono o los auriculares, o hacer clic derecho en el icono. El clic izquierdo sigue silenciando el micrófono o desactivando la escucha. Ambos estilos usan el mismo editor.

Selecciona **Micrófono** y **Altavoces y auriculares**, ajusta sus niveles y pulsa **Guardar cambios**. Si conectaste un dispositivo mientras el panel estaba abierto, pulsa **Actualizar dispositivos y fuentes**. Cuando haces una prueba del micrófono, detén la prueba antes de guardar. **Cancelar** descarta el borrador.

Los botones para guardar o cancelar quedan fuera del área que se desplaza. La lista de dispositivos se vuelve a consultar al abrir el editor. Las respuestas de guardado se asocian a la petición correspondiente. Si falla, se conserva el borrador y se muestra el error. Volver a los ajustes generales conserva los cambios de apariencia en curso.

## Qué fallaba en las llamadas

- En 0.24.0, la validación rechazaba una dirección de voz que incluía una ruta numérica. El rechazo `INVALID_ENDPOINT` ocurría antes de abrir la conexión segura. El motor admite un único segmento de 1 a 20 dígitos ASCII en los servidores de voz de Discord. Conserva los ceros y el puerto, valida el destino y rechaza rutas ajenas o manipuladas. Sigue admitiendo el formato sin segmento.
- En las primeras copias de diagnóstico, la compilación aislada del motor omitió el proveedor criptográfico de TLS. La conexión TCP podía establecerse y después agotarse el tiempo de espera. Ahora el motor declara el proveedor explícitamente y una prueba en memoria comprueba el primer mensaje de TLS. Se mantiene el protocolo de voz v8 y la exigencia de cifrado DAVE para transmitir.
- La lista del canal y la vista principal usaban criterios diferentes para resaltar a quien hablaba. La lista, el avatar inferior, las tarjetas y el vídeo ampliado comparten ahora el estado de la llamada actual. A solas el borde verde indica actividad local. Por sí solo no confirma que otra persona esté recibiendo audio.

## Evidencia y límites

El usuario confirmó entrada y audio en un canal de servidor con la compilación completa de prueba 0.24.1 (`b490e57d`). La 0.25.0 incorpora además los cambios visuales y de edición de audio. La confirmación en vivo corresponde únicamente a esa prueba de servidor.

- Suite sin red con `cargo test --workspace --locked --offline`. Pasaron 1.179 pruebas, ninguna falló y 12 pruebas opcionales quedaron sin ejecutar.
- Se repitieron por separado las 68 pruebas del motor de voz, incluida la negociación inicial de TLS en memoria. Están incluidas en el total anterior.
- Las pruebas de interfaz simularon clics en las dos distribuciones, cambio de dispositivo y volumen en una ventana compacta, cancelación, respuesta tardía y fallo de guardado. Se comprobaron los bordes al hablar y al silenciar, con vídeo ampliado y al cambiar de llamada.
- Compilación optimizada, comprobación de todos los destinos y validación estática de los 42 archivos del paquete. La descarga pública coincidió con el tamaño y el SHA-256 locales. Véase el [acta de publicación](../evidence/publication-0.25.0.json).

El instalador no se ejecutó durante las comprobaciones. El agente no abrió cuentas, llamadas ni dispositivos. Quedan pendientes las pruebas reales de los nuevos controles, la entrada a llamadas privadas y de grupo y la estabilidad en sesiones largas. La entrega no incluye una medición nueva de RAM.
