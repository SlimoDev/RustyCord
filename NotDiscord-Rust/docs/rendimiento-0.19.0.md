# NotDiscord 0.19.0 · Rendimiento e interfaz

La actualización estándar del 3 de diciembre de 2026 añade un panel de rendimiento y reduce trabajo repetido en vídeo, emojis, historial y ajustes. Se clasificó como mediana por las nuevas funciones. La implementación es propia. NotDiscord+ conserva su versión.

## Medir una llamada

**Ajustes → Rendimiento** muestra los contadores del cliente y del grupo multimedia. En una llamada se acumulan datos en memoria aunque cierres el panel. Después de colgar puedes desplegar **Última llamada**.

| Acción | Resultado |
|---|---|
| Guardar llamada | Guarda el resumen actual, incluso antes de colgar. Un resumen parcial lleva `finished=false`. |
| Guardar al terminar cada llamada | Opción desactivada inicialmente. Una vez aceptada con **Guardar cambios**, sustituye el último resumen local cuando termina una llamada con lecturas. |
| Medir y guardar 30 min | Mide también el chat o el reposo. Continúa con Ajustes cerrado y en la bandeja. **Detener y guardar** permite finalizar antes. |
| Copiar ruta | Copia la carpeta local que utiliza la instalación. |

Para un ensayo comparable, empieza en el chat, entra en voz, comparte pantalla y vuelve al chat cinco minutos antes de terminar. Repite con la misma resolución, FPS y secuencia. Conserva abierta la aplicación y la misma cuenta hasta finalizar. Cambiar de cuenta o de generación retira la medición anterior. El informe no necesita nombres de servidores, usuarios o juegos.

Las capturas muestran la interfaz real con **datos ficticios**, incluida la barra de 170,7 MB. [Ventana estrecha](rendimiento-0.19.0/estrecho.png) · [Opciones de emojis](rendimiento-0.19.0/interfaz.png)

![Panel con datos de ejemplo](rendimiento-0.19.0/panel.png)

## Leer los informes sin abrir el cliente

En una instalación estándar los dos archivos están en `%LOCALAPPDATA%\NotDiscord\shared`. Cada archivo reemplaza solo el anterior del mismo tipo. No hay subida automática, historial de mensajes, identificadores de procesos ni grabación audiovisual. Para eliminar el informe de disco basta con borrar el JSON correspondiente.

- `notdiscord-call-performance.json` contiene la última llamada guardada.
- `notdiscord-performance.json` contiene la última medición manual guardada.

El [lector](../scripts/read-performance.ps1) permite que una persona o un asistente local consulte las cifras sin iniciar el programa ni acceder a datos de la cuenta. Desde la raíz Rust se puede ejecutar lo siguiente. Con una carpeta personalizada, añade `-Directory` y la ruta copiada del panel.

```powershell
.\scripts\read-performance.ps1 -Kind call | Format-Table phase, valid_ram, mean_mb, peak_mb, mean_cpu_percent, mean_ui_ms
.\scripts\read-performance.ps1 -Kind session | ConvertTo-Json
```

## Qué indican los números

- La barra suma **memoria privada residente** cada tres segundos. Atribuye procesos mediante los [grupos de procesos de Windows](https://learn.microsoft.com/en-us/windows/win32/procthread/job-objects) que ya usa el motor multimedia. Comprueba pertenencia y vigencia. Incluye receptores propios dentro del grupo. Excluye otras instancias, programas, páginas compartidas y GPU.
- La memoria privada comprometida tiene su propia cifra. El panel usa MB decimales. El Administrador de tareas puede mostrar otras unidades o columnas. [Compatibilidad del contador privado de Windows](https://learn.microsoft.com/en-us/windows/win32/api/psapi/ns-psapi-process_memory_counters_ex2).
- Mínimo, media, pico y lecturas sobre 200 MB usan solo totales completos. P95 abarca las últimas 600 lecturas completas. El grupo puede cambiar entre muestras. Un guion indica falta de datos. En el JSON, `count=0` indica que la métrica no tiene valor. Un pico de menos de tres segundos puede pasar inadvertido.
- La CPU se expresa como porcentaje de la capacidad total del equipo y requiere dos lecturas comparables. El tiempo de interfaz mide la preparación de cada actualización visible, sin la espera entre actualizaciones ni la presentación en GPU. Superar 16,7 ms consume el presupuesto de un fotograma a 60 Hz. El contador no mide directamente los FPS ni detecta cortes de audio.
- El informe distingue chat, segundo plano, conexión, voz, cámara, recepción, pantalla compartida y envío con recepción. Es una clasificación de la actividad local. No confirma lo recibido por la otra persona.

## Resultados y límites

[Datos numéricos de los ensayos](rendimiento-0.19.0/mediciones.json)

### Emojis

Dos comparaciones de la misma versión con el interruptor **Emojis ligeros durante llamadas** encendido y apagado. Orden normal, ligero, ligero, normal. Cada proceso de prueba hizo 20 ciclos con 36 emojis por ciclo y peticiones de 16, 32, 64 y 192 px. La llamada era simulada. Se muestreó cada 250 ms la memoria residente del proceso, incluidas las páginas compartidas.

| Pico residente | Normal | Ligero | Reducción |
|---|---:|---:|---:|
| Par 1 | 109,90 MiB | 69,43 MiB | 40,47 MiB |
| Par 2 | 107,82 MiB | 68,52 MiB | 39,30 MiB |

El interruptor viene activado. En una llamada limita a 64 px la preparación de emojis nuevos en las vistas ordinarias. Conserva el tamaño en pantalla y reutiliza las texturas disponibles. Al pasar el cursor, abrir una vista previa o colgar, se solicita la resolución habitual cuando es necesaria. El ahorro puede ser mínimo si el tamaño físico ya era menor. Se puede desactivar en **Ajustes → Interfaz**.

### Vídeo y memoria

El [lector multimedia](../crates/app/src/media.rs) y el [almacén de fotogramas](../crates/core/src/video.rs) reutilizan reservas de igual tamaño y priorizan el fotograma reciente. La reserva libre por almacén llega hasta 3,52 MiB y comparte el límite existente de 8 MiB con los fotogramas pendientes. Ocultar una fuente invalida las reservas en tránsito. Se preservan la resolución, la cadencia y la conversión de color y alfa que necesita egui.

La prueba de imágenes, GIF y vídeo sintético completó 24 ciclos en 91 segundos. La memoria retenida por las texturas volvió al nivel inicial y no quedaron fotogramas pendientes tras cerrar cada vista. El proceso llegó a 68,46 MiB residentes y a 20,33 MiB de memoria privada comprometida. La primera cifra incluye páginas compartidas.

Para comprobar la contrapartida de reutilizar memoria, se repitió el mismo recorrido en procesos nuevos de pruebas de la 0.18.0 y 0.19.0, alternando el orden. Cada ejecución hizo 11 ciclos, con lecturas de memoria privada residente cada 250 ms. Los máximos son valores observados, sin exposición a la red o al motor multimedia.

| Pico privado residente | 0.18.0 | 0.19.0 | Cambio |
|---|---:|---:|---:|
| Par 1 | 16,38 MiB | 18,68 MiB | +2,30 MiB |
| Par 2 | 15,60 MiB | 18,75 MiB | +3,15 MiB |

Las pruebas verificaron la reutilización de la misma dirección de memoria. Mantener espacio reutilizable entre fotogramas tiene un coste potencial mientras la fuente está visible. La comparación incluye todos los cambios entre versiones. No permite atribuir la diferencia únicamente al vídeo ni deducir un ahorro neto al combinar estos picos con el ensayo de emojis.

### Historial e interfaz

Se eliminó un mapa de alturas de mensajes que se reconstruía en cada actualización y nunca se consultaba para dibujar. Se mantiene la geometría usada para anclar el desplazamiento. En Ajustes, la paleta, el estilo y el zoom se aplican cuando cambian sus valores.

Se repitió tres veces el [ensayo del chat](../crates/app/src/ui/performance/tests.rs) en procesos nuevos con compilación optimizada, a 1280 × 800 y con el cursor en movimiento. Los mensajes eran de dos líneas, con negrita y sin adjuntos. Se descartaron las primeras 12 actualizaciones de cada fase y se midieron las 120 siguientes. La segunda columna es la mediana de las tres medias.

| Mensajes | Tiempo medio típico | Máximo observado | Más de 16,67 ms |
|---|---:|---:|---:|
| 20 al empezar | 0,34 ms | 0,51 ms | 0 de 360 |
| 200 | 2,68 ms | 5,01 ms | 0 de 360 |
| 20 al volver | 0,36 ms | 0,67 ms | 0 de 360 |

Se cronometró la generación de la interfaz completa con egui, sin presentación en pantalla ni GPU. Las muestras de memoria del proceso de pruebas se tomaron cada 12 actualizaciones. No representan el cliente en reposo. Este ensayo empieza en la 0.19.0 y no mide la mejora respecto a la 0.18.0. Se puede repetir con el comando siguiente.

```powershell
cargo test -p notdiscord --release --lib --locked performance_bench_offline_chat -- --ignored --nocapture
```

## Cómo acercarse al aspecto de Discord

No hace falta eliminar funciones ni simplificar toda la interfaz. Con diez veces más mensajes de texto, preparar la misma ventana tardó unas ocho veces más. Incluso con 200 mensajes, el máximo fue de 5,01 ms. Hay margen para afinar la apariencia en este escenario. Propongo estas mejoras para próximas versiones.

1. **Historial largo.** Aunque se recorta el dibujo al área visible, [NotDiscord calcula la geometría de cada mensaje retenido](../crates/app/src/ui/chat.rs#L399). [RustCord reutiliza alturas lejos del área visible](https://github.com/VRonGitHub/RustCord/blob/72ba850d8bef659a703a00a3a1ad69b63240eba1/apps/rustcord/src/ui/chat.rs#L1648-L1662). Empezaría con texto estático, invalidando alturas al editar, cambiar el ancho o el zoom. Comprobar selección, saltos, lectura y desplazamiento al cargar imágenes antes de extenderlo a mensajes complejos.
2. **Parecido visual.** Afinar el ancho de las columnas, la jerarquía tipográfica, la alineación de avatares, las separaciones y los botones al pasar el cursor. Comparar capturas a 100 % y 150 %. Mantener iconos vectoriales y superficies nativas con colores del tema.
3. **Efectos y medios.** Reservar animaciones y máxima resolución para elementos visibles. Conservar vistas previas estáticas para GIF, detener animaciones ocultas y evitar trabajo repetido al moverse el cursor. Probar cada cambio con la misma conversación y los mismos medios.
4. **Criterio para aceptar cambios.** Comparar tiempo de interfaz, lecturas superiores a 16,7 ms, CPU, RAM privada y cortes percibidos en la misma máquina. Mantener los objetivos de 60–90 MB de media y 200 MB en llamada como referencias pendientes de comprobación real.

## Verificación

La revisión `18d331408f28f51d670527611b51e5161dd29a09` pasó 1.119 pruebas automáticas. Se ejecutaron pruebas adicionales del historial y de recursos sin conexión. Se comprobaron la atribución de un proceso hijo de prueba, la exclusión de procesos ajenos, la retirada de muestras antiguas, la exportación voluntaria, el zoom, el reciclaje de vídeo y la equivalencia de píxeles. El [comprobante](../evidence/publication-0.19.0.json) identifica el instalador descargado de GitHub y su huella.

No se ejecutó el cliente ni el instalador. No se usaron cuentas, cámara, micrófono o llamadas reales. Los ensayos no garantizan un máximo conjunto de 200 MB ni prueban que un cliente sea más rápido que el otro en una transmisión real.
