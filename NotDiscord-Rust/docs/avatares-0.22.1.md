# NotDiscord 0.22.1 · Recuperar el chat clásico

[Descarga para Windows x64](https://github.com/SlimoDev/RustyCord/releases/tag/NotDiscord-v0.22.1) · [Verificación del instalador](../evidence/publication-0.22.1.json)

En 0.22.0, **Mensajes → Compactos** reemplazaba la foto del autor por la hora. Esta corrección pequeña recupera el diseño clásico de NotDiscord en ambos estilos. La imagen de 40 puntos aparece a la izquierda, con el nombre y la hora arriba y el mensaje debajo. Los mensajes seguidos del mismo autor comparten cabecera.

## Qué ocurre al actualizar

La preferencia anterior de mensajes compactos vuelve al diseño clásico. Esto afecta también a quienes habían elegido ese formato a propósito. Si quieres seguir sin fotos, selecciona **Ajustes → Interfaz → Mensajes → Compactos sin avatar** y guarda. Las elecciones nuevas se conservan. El estilo de escritorio, la densidad de navegación, la escala y la separación personalizada de mensajes se mantienen.

## Comparación

Ambas capturas usan la misma conversación ficticia y el código de la interfaz. La primera reproduce la disposición anterior sin fotos y la segunda muestra el diseño clásico recuperado.

**Antes**

![Chat compacto sin fotos](avatares-0.22.1/antes.png)

**Diseño recuperado**

![Chat con la foto grande a la izquierda, el nombre y la hora arriba y el mensaje debajo](avatares-0.22.1/despues.png)

## Comprobaciones

Pasaron 1.153 pruebas automáticas. Se mantuvo intacto el código que dibuja los mensajes. La prueba nueva carga preferencias antiguas, alterna ambos estilos y formatos, comprueba la foto, la inicial si falta, el tamaño, la alineación, la hora, el texto bajo la cabecera y el destinatario al pulsar el avatar. Se reutiliza la caché existente.

Las pruebas usan imágenes en memoria. No se midió la RAM del cliente ni se comprobaron las descargas de avatares de una cuenta real. No se ejecutaron el cliente ni el instalador. NotDiscord+ y el plan de tiempos de carga quedan sin cambios.
