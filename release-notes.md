# Subtítulos DaVinci v4.0.0

> Modified version of [AutoSubs](https://github.com/tmoroney/auto-subs) by [Tom Moroney (@tmoroney)](https://github.com/tmoroney) (MIT) · [Español](#novedades)

## What's New
- Added **purple rebrand, new app icon, and independent IDs** (`SubtitulosDaVinci` / `com.subtitulosdavinci` / `subtitulos-davinci`) so this modified version of [AutoSubs](https://github.com/tmoroney/auto-subs) can coexist safely alongside the original app.
- Reorganized repository layout directly at the root (`SubtitulosDaVinci-App/`, `Resolve-Integration/`, `Adobe-Extension/`, `docs/`).
- Added **Automatic**, the new default model: it detects the language from the sound and transcribes with Parakeet TDT 0.6B v3 in its 25 languages, and with Whisper base in the rest.
- Added recordings in several languages, a list of the languages that may be spoken, and how sure the app is of what it detected.
- Added a review of what is doubtful: a filter that shows only that, and a way to transcribe any part again, in the language you say.
- Added Resolve's own subtitle track as a second way to insert, with every subtitle checked afterwards.
- Added subtitle styles with professional limits: Standard, YouTube, Vertical, Broadcast, Film & TV and Custom.
- Added undo, splitting and joining subtitles, times you can edit, and a warning when a subtitle is too fast to read.
- Added WebVTT, and importing the models from a folder for computers without internet.
- Added disk images for both kinds of Mac and an AppImage for Linux.

## Improvements
- Improved when subtitles start and end: they follow the voice, at the exact frame of the timeline at any frame rate, for hours.
- Improved how text is split: whole phrases, a new sentence in a new subtitle whenever possible, balanced lines, and rules of their own for Chinese, Japanese, Korean and Thai.
- Improved videos with quick cuts: when a sentence is cut short, the app drops most of the endings that were made up.
- Improved the work with Resolve: captions always go on a new track, your tracks, marks, page and render settings are put back, and stopping halfway removes only what the app added.
- Improved long captions, which are made smaller so they stay inside the frame, and captions in alphabets that the default font doesn't have.
- Improved captions of vertical videos: they go higher, clear of the description and the buttons of TikTok, Reels and Shorts.
- Improved key terms: the names you list come out spelled your way when somebody says them, and hardly ever where they were not said.
- Improved conversations: when people interrupt each other, whoever was left without text is heard again alone.
- Improved Parakeet on older Intel and AMD processors, where it got some words wrong.
- Improved work with several timelines: the app asks before it adds subtitles to a timeline they were not made from.
- Improved cancelling: it works at any moment, also while Resolve exports the audio.
- Improved editing: every change is saved, also the last one before you close the app.
- Improved importing SRT files: it takes the ones of other programs, whatever their encoding.
- Improved downloads: the app asks first, carries on where it was and checks every file.
- Improved where the models are kept: with the rest of the app's files, which cleaning programs leave alone. The ones you have are moved there.
- Improved error messages: what happened, what to do, and a button that copies the details without your files' names.

## Removed
- Removed the translation with Google, because it sent your text to the internet. Whisper can still translate into English, and Canary between its languages, on your computer.
- Removed the search for updates when the app starts. New versions are on the releases page.
- Removed FFmpeg. The app reads the usual files on its own; if FFmpeg is installed, it uses it for the rest.

## Good to know
- The installers are not signed. The README explains the warnings of each system.
- DaVinci Resolve was only tried in its free edition, 21.0.4.5, on macOS. On Windows and Linux the installers and the transcription are tested, without Resolve.

---

## Novedades

> Versión modificada de [AutoSubs](https://github.com/tmoroney/auto-subs) por [Tom Moroney (@tmoroney)](https://github.com/tmoroney) (licencia MIT).
- **Nueva identidad morada, nuevo nombre e ícono** (`SubtitulosDaVinci` / `com.subtitulosdavinci` / `subtitulos-davinci`) para convivir sin conflictos con el [AutoSubs](https://github.com/tmoroney/auto-subs) original.
- Estructura de carpetas reorganizada en la raíz del repositorio (`SubtitulosDaVinci-App/`, `Resolve-Integration/`, `Adobe-Extension/`, `docs/`).
- **Automático**, el nuevo modelo por defecto: detecta el idioma por el sonido y transcribe con Parakeet TDT 0.6B v3 en sus 25 idiomas y con Whisper base en los demás.
- Grabaciones en varios idiomas, lista de los idiomas posibles y qué tan segura está la app de lo que detectó.
- Revisión de lo dudoso: un filtro que enseña solo eso, y volver a transcribir cualquier tramo en el idioma que digas.
- La pista de subtítulos propia de Resolve, como segunda forma de insertar, con cada subtítulo comprobado después.
- Estilos con límites profesionales: Estándar, YouTube, Vertical, Televisión, Cine y TV y Personalizado.
- Deshacer, dividir y unir subtítulos, tiempos editables y aviso cuando un subtítulo va demasiado rápido para leerlo.
- WebVTT, e importar los modelos desde una carpeta para equipos sin internet.
- Imágenes de disco para los dos tipos de Mac y AppImage para Linux.

**Mejoras**
- Los subtítulos empiezan y acaban con la voz, en el fotograma exacto a cualquier velocidad, durante horas.
- El texto se parte en frases enteras, con cada oración en su subtítulo siempre que se puede y líneas parejas, y con reglas propias para chino, japonés, coreano y tailandés.
- En los videos con cortes rápidos, cuando una frase queda a medias la app quita casi siempre el final inventado.
- Los subtítulos van siempre a una pista nueva; tus pistas, marcas, página y ajustes de exportación vuelven a su sitio, y si lo detienes a medias se quita solo lo que añadió la app.
- Los subtítulos largos se achican para caber en el cuadro, y los alfabetos que la fuente no tiene se escriben con otra que sí.
- En los videos verticales los subtítulos van más arriba, para que no los tapen la descripción y los botones de TikTok, Reels y Shorts.
- Los términos clave que escribes salen escritos así cuando alguien los dice, y casi nunca donde se dijo otra cosa.
- Cuando dos personas se interrumpen, a la que se quedaba sin texto se la escucha aparte.
- Parakeet ya no se equivoca de más en procesadores Intel y AMD antiguos.
- Si hay otra línea de tiempo abierta, la app pregunta antes de poner ahí los subtítulos.
- Cancelar funciona en cualquier momento, también mientras Resolve exporta el audio.
- Cada cambio que haces en los subtítulos se guarda, también el último antes de cerrar la app.
- Se pueden importar los SRT de otros programas, sea cual sea su codificación.
- Las descargas piden permiso, siguen donde iban y se comprueban.
- Los modelos se guardan con los demás archivos de la app, donde los programas de limpieza no los borran. Los que ya tenías se mueven ahí.
- Los errores dicen qué pasó y qué hacer, con un botón que copia los detalles sin los nombres de tus archivos.

**Lo que se quitó**
- La traducción con Google, porque enviaba tu texto a internet. Whisper todavía traduce al inglés y Canary entre sus idiomas, en tu computador.
- La búsqueda de actualizaciones al abrir. Las versiones nuevas están en la página de descargas.
- FFmpeg. La app lee sola los archivos habituales; si lo tienes instalado, lo usa para el resto.

**Conviene saber**
- Los instaladores no están firmados. El manual explica los avisos de cada sistema.
- DaVinci Resolve solo se probó en su versión gratuita 21.0.4.5 en macOS. En Windows y Linux se prueban los instaladores y la transcripción, sin Resolve.
