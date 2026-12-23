# Subtítulos DaVinci

[English](README.md) · **Español**

Subtítulos para DaVinci Resolve hechos en tu computador, sin nube, sin cuentas y sin pagar.

La app toma el audio de tu línea de tiempo, detecta el idioma que se habla, lo transcribe y
pone los subtítulos en su sitio. También funciona con archivos sueltos y con Premiere Pro y
After Effects. > **Versión modificada de [AutoSubs](https://github.com/tmoroney/auto-subs)**,
> de **[Tom Moroney (@tmoroney)](https://github.com/tmoroney)** (licencia MIT). Renombrada, con tema
> morado e identificadores independientes para convivir con el AutoSubs original sin conflictos.

<img width="820" alt="Subtítulos DaVinci con una transcripción abierta" src="docs/images/review-es.png">

- **Detecta el idioma solo**, uno o varios en la misma grabación.
- **Transcribe en local** con Parakeet TDT 0.6B v3 en 25 idiomas y con Whisper en los demás. Si prefieres otro, hay 29 modelos para elegir.
- **Subtítulos listos para publicar**: frases enteras, dos líneas como mucho, velocidad de lectura cuidada y tiempos ajustados a la voz.
- **Dos formas de insertarlos en Resolve**: títulos Text+ con estilo o la pista de subtítulos propia de Resolve. Siempre en una pista nueva, y la app comprueba cada uno.
- **Editor**: corrige, divide, une, busca y reemplaza, escucha cada tramo y repasa solo lo dudoso.
- Funciona con **DaVinci Resolve gratuito y Studio**, en **Windows, macOS y Linux**.

## Estructura del repositorio

```text
.
|-- SubtitulosDaVinci-App/    App de escritorio (Tauri 2 + React + Rust + CLI)
|   |-- src/                  Interfaz React (tema morado, 8 idiomas, kit ui-sdk)
|   |-- src-tauri/            Backend Rust, motores ASR y puente Lua con Resolve
|   |-- scripts/              Scripts de compilación, instaladores y verificación
|   `-- tests/                Pruebas Lua simuladas para DaVinci Resolve
|-- Resolve-Integration/      Macro Fusion, diagnósticos y docs de Resolve
|-- Adobe-Extension/          Panel CEP para Premiere Pro y After Effects
|-- docs/                     Diseño, mediciones, capturas y planes previos
|-- evaluation/               Pruebas de calidad (FLEURS / OpenSLR)
|-- licenses/                 Licencias de bibliotecas de terceros
`-- Mac-Package/              Script postinstall para paquetes .pkg en macOS
```

## Cambios respecto al AutoSubs original

- Nueva identidad visual **morada** (`#7C3AED` / `#8B5CF6`) e ícono propio para diferenciarla del AutoSubs original en azul.
- Nombre, identificador (`com.subtitulosdavinci`), comando CLI (`subtitulos-davinci`), carpetas de datos, extensión Adobe (`com.subtitulosdavinci.adobe`) y script de Resolve (`SubtitulosDaVinci.lua`) independientes para coexistir sin sobrescribir el original.
- Carpetas reorganizadas directamente en la raíz del repositorio (se eliminó la carpeta envoltorio `auto-subs-main/`, `plans/` pasó a `docs/plans/` y se eliminaron archivos duplicados u obsoletos).

## Instalar

Descarga el archivo de tu sistema en
[Releases](https://github.com/nicolasvar18/Subtitulos_davinci/releases/latest):

| Sistema | Archivo |
|---|---|
| Windows 10 y 11 (64 bits) | `SubtitulosDaVinci-…-windows-x64.exe` |
| macOS 13.3 o posterior, Apple Silicon | `SubtitulosDaVinci-…-macos-arm64.dmg` |
| macOS 13.4 o posterior, Intel | `SubtitulosDaVinci-…-macos-intel.dmg` |
| Ubuntu 22.04, Debian 12 o posteriores | `SubtitulosDaVinci-…-linux-x64.deb` |
| Fedora | `SubtitulosDaVinci-…-linux-x64.rpm` |
| Rocky Linux o RHEL 8, 9 y 10, Arch y otros | `SubtitulosDaVinci-…-linux-x64.AppImage` |

En Windows, Linux y Mac con Intel el procesador debe tener AVX2 (casi todos desde 2015).
Cuenta con 4 GB de memoria libre y 1 GB de disco para los modelos.

No necesitas instalar Python, FFmpeg ni nada más.

### Los avisos del sistema

Los instaladores no están firmados: los certificados de Apple y de Microsoft se pagan cada
año. Por eso el sistema avisa la primera vez. Para saber que el archivo es el original,
compara su SHA-256 con el de `SHA256SUMS.txt`, en la misma página de descarga.

- **Windows**: en "Windows protegió su PC", pulsa **Más información** y **Ejecutar de todas formas**.
- **macOS**: arrastra la app a **Aplicaciones** y ábrela. macOS la detiene: pulsa **OK**, abre **Ajustes del Sistema > Privacidad y seguridad**, baja y pulsa **Abrir igualmente**. Solo pasa una vez.
- **Linux**: `sudo apt install ./AutoSubs-….deb`, `sudo dnf install ./AutoSubs-….rpm`, o dale permiso de ejecución al AppImage (`chmod +x`) y ábrelo.

## Primer uso

**Los modelos.** La primera vez que transcribes, la app te dice qué modelos faltan, cuánto
ocupan (810 MB los del modo Automático), de quién son y con qué licencia, y los descarga
solo si aceptas. Si se corta, sigue donde iba. Después ya no necesita internet.

**Sin internet.** En otro computador, copia la carpeta de modelos de la app
([dónde está](SubtitulosDaVinci-App/README.md#where-the-app-keeps-things)) o descarga los archivos
desde Hugging Face. En el que no tiene internet, abre el selector de modelos y elige
**Importar de carpeta…** La app los reconoce por su contenido.

## Con DaVinci Resolve

1. **Conectar.** Abre tu proyecto. En el menú de Resolve elige **Área de trabajo > Secuencias de comandos > SubtitulosDaVinci** (en inglés, **Workspace > Scripts > SubtitulosDaVinci**). Hay que hacerlo una vez cada vez que abres Resolve. Tu línea de tiempo aparece en la app.
2. **Configurar.** Elige toda la línea de tiempo o el tramo entre los puntos de entrada y salida, y qué pistas llevan diálogo. El idioma se detecta solo; si hablan varios, elige **Varios idiomas**. Elige también el estilo: Estándar, YouTube, Vertical, Televisión, Cine y TV o Personalizado.
3. **Transcribir.** Resolve exporta solo el audio y la app deja tus pistas, marcas, página y ajustes de exportación como estaban.
4. **Revisar.** Corrige lo que haga falta. El filtro **Revisar** enseña solo lo dudoso.
5. **Insertar.** Elige una de las dos formas:

| | Títulos Text+ | Pista de subtítulos |
|---|---|---|
| Qué son | Un título por subtítulo | Los subtítulos propios de Resolve |
| Se colocan | Solos | Con dos clics tuyos: la app te dice cuáles |
| Estilo | Fuente, color, borde y animación por palabra; se editan en el inspector | El de la pista |
| Van bien para | Redes sociales, estilo llamativo | Entregas con subtítulos aparte (SRT, CEA-608) y videos largos |

Los dos clics hacen falta porque Resolve 21 no deja que una app inserte subtítulos nativos:
dice que sí y no inserta nada. La app espera, comprueba el resultado y te avisa si falta
alguno.

Con más de 500 subtítulos usa la pista: Resolve guarda hasta 9 MB de memoria por cada
título Text+ hasta que abres otro proyecto o lo cierras.

**Qué no hace nunca.** No borra, mueve ni pisa nada de tu línea de tiempo. Si algo falla o
lo detienes, quita solo lo que ella añadió.

> La versión de DaVinci Resolve de la Mac App Store no es compatible. Usa la de
> [blackmagicdesign.com](https://www.blackmagicdesign.com/products/davinciresolve/).

## Con un archivo, Premiere Pro o After Effects

- **Archivo.** Elige **Archivo** y suelta uno o varios, de audio o video. Exporta SRT, VTT, texto o JSON.
- **Premiere Pro y After Effects**, en Windows y macOS. Elige el editor en la app: instala su extensión y se conecta sola. En Premiere los subtítulos llegan como pista de subtítulos; en After Effects, como capas de texto.
- **Terminal.** `subtitulos-davinci entrevista.mp4 -o entrevista.srt`. [Todas las opciones](CLI.md) (en inglés).

## Estilos

| Estilo | Líneas | Largo de línea | Letras por segundo | Duración |
|---|---|---|---|---|
| Estándar | 2 | 42 letras | 17 | 0,83 a 7 s |
| YouTube | 1 | 42 letras | 20 | 0,83 a 7 s |
| Vertical (Reels, TikTok) | 1 | 3 palabras | 20 | 0,83 a 7 s |
| Televisión | 2 | 37 letras | 17 | 1 a 7 s |
| Cine y TV | 2 | 42 letras | 20 | 0,83 a 7 s |

Todos los valores se pueden cambiar en **Personalizado**. El chino, el japonés, el coreano y
el tailandés tienen sus propios límites y reglas para partir líneas. La app nunca cambia las
palabras para que quepan.

En un video vertical los títulos Text+ van más arriba, para que no los tapen la descripción
y los botones de TikTok, Reels y Shorts. En la pista de subtítulos, súbelos tú: selecciona la
pista y cambia la posición en el inspector.

## Qué esperar

- **Idiomas de Parakeet**: alemán, búlgaro, checo, croata, danés, eslovaco, esloveno, español, estonio, finés, francés, griego, húngaro, inglés, italiano, letón, lituano, maltés, neerlandés, polaco, portugués, rumano, ruso, sueco y ucraniano. Son los que mejor salen.
- **Los demás** los escribe Whisper base, que es pequeño y se equivoca más, sobre todo en árabe e hindi. Para esos, elige un modelo Whisper más grande en la lista.
- **Medido**: palabras equivocadas por idioma, tiempos, ruido, música y silencio, en [measurements.md](docs/measurements.md) (en inglés).
- **Probado** en DaVinci Resolve gratuito 21.0.4.5 en macOS. Otras versiones, Studio, Windows y Linux tienen su [lista de comprobación](Resolve-Integration/docs/manual-checklist.md) por hacer.

**Límites**

- Con la música tan alta como la voz se equivoca más, hasta en una palabra de cada cinco.
- Si dos personas hablan a la vez, solo sale una.
- El modo Automático no traduce. Whisper puede traducir al inglés y Canary entre sus idiomas.
- No lee archivos con audio Dolby, ni AVI, MXF, MPEG-TS o WMA, salvo que FFmpeg ya esté instalado en tu computador.

## Si algo no va bien

| Qué pasa | Qué hacer |
|---|---|
| SubtitulosDaVinci no está en el menú de Resolve | Abre la app una vez: la entrada aparece sola en unos segundos, también con Resolve abierto. El menú solo se ve con un proyecto abierto. |
| La app dice "Sin conexión" | Ejecuta el script otra vez desde el menú: hay que hacerlo cada vez que se abre Resolve. |
| "Resolve no responde" | Detén la reproducción en Resolve y cierra sus ventanas abiertas: mientras tanto no atiende a la app. Sigue sola en unos segundos. |
| "Resolve no empezó a exportar" (sobre todo en Linux) | En Resolve, **Preferencias > Sistema > Almacenamiento de medios**, añade tu carpeta `Videos`. Vacía la cola de renderizado y reinicia Resolve. |
| Faltan palabras | Vuelve a transcribir ese tramo desde el menú del subtítulo. Mira también si elegiste la pista de diálogo correcta. |
| Un nombre sale mal escrito | Añádelo a **Términos clave** antes de transcribir, escrito como quieres verlo. |
| El idioma no es el que hablan | Elige **Idioma fijo**, o **Solo estos idiomas**, y repite. También puedes corregir solo un tramo. |
| Los subtítulos salen como cuadros vacíos | La fuente no tiene esas letras. La app cambia la fuente sola si puede; si no, instala una [Noto](https://fonts.google.com/noto) de ese idioma. |
| Al insertar en la pista nativa no aparece nada | Usa la opción **con código de tiempo** del menú y no borres la pista vacía que crea la app. |
| "Solo se usó Whisper" | No había memoria para Parakeet. Cierra otras apps y repite. |
| En Windows no abre | Instala [WebView2](https://developer.microsoft.com/microsoft-edge/webview2/) si tu computador no tenía internet durante la instalación. |
| La ventana sale en blanco (Linux) | Ábrela con `GDK_BACKEND=x11`. |

Si sigue igual, usa el botón para copiar el diagnóstico que aparece en el error y
[cuéntalo aquí](https://github.com/nicolasvar18/Subtitulos_davinci/issues). El diagnóstico
no lleva tus subtítulos ni tu nombre de usuario.

## Privacidad

Tu audio y tus textos no salen de tu computador. No hay cuentas, claves ni estadísticas. La
app solo se conecta a internet para descargar los modelos que aceptes, desde Hugging Face.
El audio que Resolve exporta se borra al terminar, y el de cada transcripción al cerrar la
app.

## Desinstalar

- **Windows**: **Configuración > Aplicaciones > SubtitulosDaVinci > Desinstalar**.
- **macOS**: en la app, **Ajustes > Quitar de este equipo**. Después lleva SubtitulosDaVinci a la Papelera.
- **Linux**: `sudo apt remove subtitulos-davinci` o `sudo dnf remove subtitulos-davinci`. Con el AppImage, **Ajustes > Quitar de este equipo** y borra el archivo.

Todos quitan también el script de Resolve. Tus transcripciones se quedan, salvo que pidas lo
contrario: en Windows, con la casilla **Eliminar los datos de aplicación**, que borra también
los modelos; en macOS y con el AppImage, la app te pregunta. Los paquetes de Linux dejan los
modelos y las transcripciones en [sus carpetas](SubtitulosDaVinci-App/README.md#where-the-app-keeps-things).

## Los modelos

**Automático** es el modelo por defecto y el recomendado. Los demás se eligen en la lista de
modelos de la app. Precisión según los autores del AutoSubs original, de 1 a 5.

| Modelo | Tamaño | Idiomas | Precisión |
|---|---|---|---|
| **auto** (Parakeet y Whisper base) | 810 MB | Casi 100 | 4,5 |
| parakeet | 660 MB | 25 europeos | 5 |
| orukeet | 672 MB | 25 europeos | 5 |
| canary | 1 GB | 25 europeos; traduce entre ellos | 5 |
| cohere, cohere-2, cohere-2-nano | 2, 3,5 y 0,9 GB | 14: árabe, chino, japonés, coreano… | 5, 5 y 4,5 |
| large-v3, large-v3-turbo | 3,1 y 1,6 GB | Casi 100 | 5 y 4,5 |
| medium, small, base, tiny | 1,5 GB, 480, 150 y 80 MB | Casi 100, o solo inglés (`.en`) | 4, 3, 1 y 1 |
| sense-voice | 230 MB | Chino, cantonés, japonés, coreano, inglés | 4 |
| gigaam-v3, gigaam-v4-ctc | 225 y 242 MB | Ruso (el v4, también inglés) | 5 y sin nota |
| gigaam-multilingual | 592 MB | Ruso, kazajo, kirguís, uzbeko, inglés | 4 |
| omni-asr-1b-ctc | 3,9 GB | Más de 1600, sin puntuación | 3,5 |
| moonshine-base, moonshine-tiny | 67 y 32 MB | Inglés | 2 y 1 |
| moonshine-tiny-… | 151 MB cada uno | Árabe, chino, japonés, coreano, ucraniano, vietnamita. **No comercial** | 2 a 3 |

## Licencia y créditos

El código es libre, con [licencia MIT](LICENSE). Esta es una versión modificada de [AutoSubs](https://github.com/tmoroney/auto-subs), creado por
[Tom Moroney (@tmoroney)](https://github.com/tmoroney) (a partir de la versión 3.11.0).

El reconocimiento de voz es de otros: [Parakeet TDT 0.6B v3](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3)
de NVIDIA (CC BY 4.0), [Whisper](https://github.com/openai/whisper) de OpenAI (MIT) y
[Silero VAD](https://github.com/snakers4/silero-vad) (MIT). La lista completa, con la
licencia de cada modelo y cada biblioteca, está en
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

Para compilarla o cambiar algo, lee [CONTRIBUTING.md](CONTRIBUTING.md) (en inglés).

DaVinci Resolve es una marca de Blackmagic Design, y Premiere Pro y After Effects, de Adobe.
Este proyecto no tiene relación con ellas.
