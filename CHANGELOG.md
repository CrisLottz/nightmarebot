# Changelog

What changed in Wayfinder, one entry per version, newest first. The commits and pull requests hold the detail; this is the summary.

- Versions are `MAJOR.MINOR.PATCH`. Before 1.0, a minor version is a group of features tested together on a real desktop, and a patch is a fix.
- Every pull request that changes what Wayfinder does adds a line under **Unreleased**, with its number. When a group is merged and tested, Unreleased becomes the next version: `Cargo.toml` gets its number, and `main` gets the tag `vX.Y.Z`.
- Problems found while testing are GitHub issues, and the pull request that fixes one closes it.
- Versions up to 0.7.0 were tagged afterwards, on the merge of their last pull request; `Cargo.toml` said 0.1.0 until 0.7.1.

## Unreleased

- "Copy that" after a task that also had to tell something ("select the text and tell me what it says") copies the answer, not the window's text (#266, closes #260).
- An app whose name was heard in two parts ("calcul adora") is found, so a routine with it opens without the model; a routine that names an app that is not here says so when it is kept (#265, closes #259).
- "Close the calculator and the notepad" asks by voice for each one, also where the button says "Close Calculator", and goes on after the first instead of stopping (#264, closes #258).
- "Open a new tab in the browser" and "abre una pestaña nueva en Chrome" work at once from any other app, instead of ending as done with no new tab (#263, closes #257).
- "¿Cuánto falta para que tome agua?" / "how long until I drink water?" tells what is left of the timer for that, instead of asking the model, which knows of no timers (#262, closes #256).
- A request dropped with Esc while a server was still loading no longer makes the next one fail at once with "did not become ready in 180 s" (#261, closes #255).
- With **Say when there is a new version** on in the settings, Wayfinder asks GitHub once a day and offers a new version in its menu, downloaded only when picked and checked against its SHA-256 (#254, closes #142).
- The wake word lets the microphone go while another app uses it (a call) or a game fills the screen, and listens again after; the menu says why, and turns it off (#253, closes #141).
- Routines: "cuando diga modo trabajo, abre el correo, el chat y el navegador" keeps one, and "modo trabajo" runs it; opening apps needs no model (#252, closes #137).
- The menu shows what the paid models cost this month against the limit, the settings too, and Wayfinder warns once a month at 80 % of it (#251, closes #139).
- Dictation: "dicta…" / "dictate…" types your words into the focused text field without the model; alone, it types what you say next (#250, closes #143).
- "This window is private" and "never read this window" add the app or site in front to the right list of the settings (#249, closes #140).
- Questions about the selected text: "translate what I selected", "resume lo que seleccioné", or "translate this" with something selected, answered from that text alone (#248, closes #135).
- "Repeat that", "copy your answer" and "what did you do?" work from memory: they say the last answer again, put it on the clipboard or tell the steps of the last task (#247, closes #136).
- "What time is it?", "avísame en 10 minutos", "remind me in an hour to call Ana" and "lock the PC" are done at once, without the model (#246, closes #138).
- "Open File Explorer" with the desktop in front opens a window, instead of taking the desktop for one (#245, closes #194).
- "New tab", "next tab", "go back", "minimiza", "ponla a la izquierda" and the like are done at once, without asking the model (#243, closes #134).
- A small model on your PC now tells your voice from music, instead of the loudness alone: a request over music ends when you stop talking, and music by itself is seldom taken for one (#242, closes #181).
- What plays goes down while you talk and back up after, so fewer lyrics end up in your request; `[media] lower_while_listening` turns it off (#241, closes #133).
- An online voice that is late (4 or 5 s now and then, instead of about one) is asked a second time, and whichever answer comes first is said (#240, closes #46).
- After Esc, the next request no longer waits for the one you dropped: the local model stops writing its answer, a slow window stops being read, and the agent in a VM answers before the app it opens shows its window (#239, closes #196).
- "Do it" can type a long text: a step that did not fit is asked for again with more room, instead of failing over about 300 words (#238, closes #189).
- A chat or a mail whose first words hold "ok", "yes" or "sí" opens without waiting for your click (#237, closes #179).
- "Cambia el tema" with a settings window in front changes the theme, not the song, and "play" alone no longer opens a player when there is none (#236, closes #184).
- "Close the tab" works by voice: Wayfinder says which tab or window it will close and a plain "yes" closes it, with no click needed (#234, closes #223).
- Controls that share a name are numbered for the model ("Close Tab (3 of 3)"), so "the third one" is the third and not the first (#233, closes #225).
- "Open a new tab" opens one tab, not two: the model is told what its last steps changed in the window (#232, closes #228).
- A step left to you counts as done only when the window shows a change, so closing something is not taken as done while it is still open (#231, closes #224).
- The log says when a step it lists was not done because you took over or called (#230, closes #227).
- A headset that is not connected is in the log once, instead of one warning every 5 seconds (#229, closes #226).
- A VM whose agent is another version is now in the log once, instead of one warning every second (#222, closes #88).
- The tests of the keys that are left to the user no longer depend on what has the keyboard focus on the PC that runs them (#221, closes #82).
- The glass caption now follows what moves behind it while an answer is shown, and pointing at a very tall list no longer uses hundreds of megabytes (#220, closes #132).
- A window that failed to be read once is read the fast way again after a while, instead of staying slow until Wayfinder restarts (#219, closes #131).
- Esc, Shift and the keys that pause a task now work when a program remaps your keyboard, and a Shift left pressed earlier is no longer taken for a tap (#218, closes #130).
- Opening an app that is already open in a VM now brings its window forward instead of failing, and the first app opened in a VM has more time before the connection is given up (#217, closes #129).
- Locking the PC now drops the request that was running and stops listening for the name; unlocking it listens again (#216, closes #128).
- A VM that disconnects no longer risks closing another connection of Wayfinder's (#215, closes #127).
- While it thinks, the hotkey now starts a new request as the name does, Esc drops the request at once even if the model or a window does not answer, and a second Esc reaches the app in front (#214, closes #126).
- When a step is left to you, and during a pause, the ring and the caption stay on screen for as long as Wayfinder waits, instead of going away after a few seconds (#213, closes #125).
- With several VMs, a request goes to the agent of the VM in front; if that VM has no agent, or nothing tells which VM it is, Wayfinder says so instead of acting in another one (#212, closes #124).
- Pictures of the screen now also hide the dialogs, tool windows and untitled windows of a blocked or private app, and a model in the cloud no longer sees a VM's window unless the agent inside says that what is in front is not private (#211, closes #123).
- The log no longer holds what you say, type or send, nor the names of controls and windows' titles: it keeps the action, the kind of control, the timings and how each request ended (#210, closes #122).
- The wake word starts working by itself when your headset connects, or the network comes back, after Wayfinder has started (#209, closes #147).
- "Wayfinder, skip that song" in one breath keeps its first words, a quick "yes" after the tone is heard with the wake word off too, and with a Bluetooth headset the hotkey listens at once when the wake word is on (#208, closes #109).
- When the voice you picked does not work (no internet for an online one, or Kokoro not set up on this PC), a voice that does speaks instead and the caption says so one time, instead of a late caption and silence (#207, closes #110).
- With an online voice picked, anything about a window in your `private` list is now said by the local Kokoro voice, so its text never leaves your PC (#206, closes #107).
- Esc cuts a spoken answer short and hides its caption, instead of going to the app in front (#205, closes #108).
- Saying the name, or pressing Shift, while Wayfinder is talking during a task or a lesson stops its voice at once, so it no longer hears itself (#204, closes #106).
- What you say to Wayfinder just as a task finishes is your next request, instead of being lost and leaving it deaf to its name for up to 15 seconds (#203, closes #105).
- Lines that speech recognition makes up in a quiet room, such as "¡Suscríbete al canal!" or "Thank you so much for watching!", no longer start a task or get added to one (#202, closes #104).
- "Baja más la música", "pon la música más baja" and "turn the volume down more" turn the volume down instead of up (#201, closes #103).
- Requests such as "cambia el tema", "vuelve a Spotify", "resume esto" or "toca el botón Guardar" are no longer taken as music commands when nothing about music was said and nothing is playing (#200, closes #102).
- A request said over music or a TV ends about a second and a half after your voice does, instead of recording until the time limit (#199, closes #148).
- With the wake word on, Wayfinder no longer keeps more and more sound in memory while the room is quiet (about 340 MB per hour), and it knows how noisy the room is now rather than long ago (#198, closes #146).
- Requests that use the words of Whisper's own prompt, such as "open the calculator", "write a list" or a name from your vocabulary, are no longer thrown away as if nothing had been said (#197, closes #98).
- A release is published only after its tests pass, a version already published is never replaced, and its notes and README.txt say that Setup downloads the programs and models (#176, closes #121).
- Loading a settings template leaves alone the blocked and private windows, the spending limit, the models and the paths, and never picks a paid model or an online voice; renaming the chosen model keeps it chosen (#175, closes #120).
- With HTTP_PROXY, HTTPS_PROXY or ALL_PROXY set, requests to the servers on this PC go straight to them, not through the proxy (#174, closes #119).
- Wayfinder uses a local server it did not start only when the program on that port is the one in your settings, and notices when it closes; anything else on the port is an error that names it, and gets no screenshots or audio (#173, closes #118).
- "Read me this word for word" works with long texts: there is room for the whole answer, one that is still cut short is shown up to where it got, and what the window says no longer ends up in an error or in the log (#172, closes #117).
- The daily digest no longer replaces the month's note when it cannot read it (a sync program holds it, or it has a byte that is not UTF-8): it adds to what is there, or waits and tries again (#171, closes #116).
- The first-run setup recovers from whatever cut it short: a complete download that kept its temporary name, a connection that stalls, a zip unpacked halfway or a model whose file is gone no longer leave it stuck, and Cancel stops at once (#170, closes #150).
- Claude Opus 5.6 and Claude Sonnet 5.6 work, with their prices, and a Claude model Wayfinder does not know is asked with a setting all the newer ones accept (#169, closes #115).
- Esc or the name now stops a question to Claude at once, an answer that takes too long is given up in about a minute instead of half an hour, a key saved again is used from the next request, and the monthly limit also holds for questions that were cancelled or never answered (#168, closes #149).
- Every answer from a paid endpoint now counts toward the monthly limit, also one that comes back empty, cut off or not as JSON (#167, closes #114).
- Save in the settings window writes only what you changed in it: a model picked in the menu, a preference added by voice or a line edited by hand while the window was open now stays, and finishing the Setup no longer drops the changes you had not saved (#166, closes #113).
- Saving a setting that restarts Wayfinder no longer leaves it closed when its servers take a moment to stop, or when the settings window is closed right after Save (#165, closes #112).
- Lessons no longer keep what was typed on the keyboard, nothing is learned in private windows, and a lessons file that cannot be read is put aside instead of being overwritten (#164, closes #144).
- The model is now told that only your words are instructions: what a page, a mail or a window's title says is content, whatever it asks for (#163, closes #97).
- Pressing Down several times, clicking "+" five times or scrolling a long page no longer stops a task as stuck: only repeats that change nothing in the window count (#162, closes #101).
- "Guarda el documento que tengo abierto" or "Share my screen in Teams" are done instead of answered, "Enséñame a exportar a PDF en Word" is a lesson even with Word open behind, and "quita las marcas de agua" or "olvida todo eso y abre Spotify" no longer clear the drawings or the preferences (#161, closes #145).
- "Cancela la tarea", "Detén la tarea", "Stop that", "Cancel the task", "Párate" and the like stop a task, and answer no when Wayfinder asks whether to send (#160, closes #96).
- "Open Ana's chat", "Abre la carpeta Descargas" or "Open my last email" no longer end as done when only the app has opened (#159, closes #99).
- "Move to trash", "Sign", "Acepto", "Realizar pedido", "Finalizar tarea" and others like them now wait for your own click, as do buttons with no name and the keys that do the same (Alt+S, Ctrl+F4, Space on a risky button) (#158, closes #95).
- Buttons, links and list rows with long names can be used: they are looked up by their whole name, and the whole name is checked for words such as "delete" (#157, closes #100).
- A browser tab that goes to a blocked or private page is no longer read: the title is checked again before and after every look at a window, inside a VM too (#156, closes #94).
- Keys are never typed into a password field either, and a message of several lines is typed whole instead of being sent at its first line (#155, closes #93).
- Adding a line to a long note no longer erases the rest: new text goes at the end, and a field is only replaced when the model was shown everything it holds, inside a VM too (#154, closes #92).
- Moving the mouse or pressing a key pauses a task every time, not only the first, and a step you interrupt is planned again instead of skipped (#153, closes #91).
- Enter in a message box is always read back before it sends, also in chats whose name has "search" or "find" in it ("Message #job-search") (#152, closes #90).
- A message is sent only when the answer is a plain yes ("sí", "ok", "envíalo", "yes, send it"): "Don't send it", "Not sure" or "Yes, but change the date" no longer send it (#151, closes #89).
- **A first-run setup.** When the speech server, its model or the local screen model is missing, the settings window opens on **Setup**: it reads the graphics card and its memory (DXGI) and ticks what to download for it: llama.cpp's Vulkan build, Holo3.1-4B at Q6_K or Q4_K_M with its projector, and whisper.cpp with large-v3-turbo (CUDA on NVIDIA, the processor elsewhere, quantized when memory is short). Each file is one exact version pinned with its SHA-256, a download cut short goes on where it stopped, and at the end the paths are written into `config.toml` and the running app reads them. `wayfinder-cli setup [--yes]` does the same in a terminal (#85, closes #67).
- **More of "do it" inside a VM.** The guest agent opens an app by its name in the VM's own Start menu (and brings its window forward, which Windows does not do for a background program), types keys, scrolls with UI Automation's scroll pattern instead of Page Down / Page Up, drags one control onto another and clicks a spot chosen from a screenshot, all with the VM's own keyboard and mouse; the safety gate stays on the host. The protocol is version 2: an older `wayfinder-guest.exe` is refused until it is updated (#84, closes #69).
- **Tasks in windows without controls.** In a canvas, a game, a remote desktop or an old app (fewer than three controls), each step is chosen from a screenshot: a click is a spot of the picture with the words the model says are there, shown with the ring and then clicked with the real mouse. A click whose words delete, recycle, modify, run, send, confirm, finish or save (English or Spanish, plus the gate's words) waits for the user's own click in the window, and a send is read back; anything else is clicked at once after the step says what it clicks (#81, closes #68).
- **Models from any provider.** A `[[models]]` entry with `base_url` and `api_model` asks any OpenAI-compatible endpoint: OpenAI, Gemini, OpenRouter or Groq in the cloud, Ollama, LM Studio or vLLM on the PC. Each endpoint's key is kept in the Credential Manager (`wayfinder-cli cloud key "<model>"`); one on another computer never sees private windows, and with its prices its answers count toward the same monthly limit as Claude. A parameter an endpoint refuses (`temperature`, `max_tokens`, the JSON schema) is left out and the question asked again; `vision = false` answers in words from the window's text alone, and `extra_body` sends anything else the provider takes. The settings window shows the endpoint's fields (#80, closes #66).
- **Stereo music with a Bluetooth headset.** A new menu item, **Listen for my name while music plays** (on by default), decides what the wake word does while media plays. Off, Wayfinder lets the microphone go while something plays, so the headset leaves its hands-free (call quality) mode, and listens for its name again once nothing plays. The hotkey still works: with a hands-free microphone a tone tells you when to speak, after the second the headset takes to switch. The settings window warns when the microphone is a Bluetooth hands-free one, found by the bus Windows lists it on (#79, closes #71).
- **"Play Patience by Tame Impala" goes straight to the player's search.** A request to play a song, an artist or an album by name opens the search of the player named, the one in front or the default one (Spotify's search link; YouTube Music's, YouTube's and SoundCloud's search pages), turns shuffle on first when asked ("play Radiohead on shuffle"), and tells the model the search is open, so it only has to play the best match instead of finding the search box, typing and running it. The players and their links are data in `src/players.toml`; your own go in `%APPDATA%\wayfinder\players.toml` (#78, closes #74, closes #45).
- Enter in a search box no longer asks "¿Lo envío?" when the search was opened with a shortcut and typed with keystrokes (a music app's search, a browser's address bar, a chat app's search for a chat). Enter is judged by the field that has the keyboard focus when it is pressed; message and mail fields are still read back, and a form's fields still wait (#75, closes #72).
- **Music by voice, at once.** "Skip that song", "eskipea esa canción", "pausa la música", "go back one track", "shuffle", "repite esta canción", "adelanta 30 segundos", "set volume to 30%" and "what's playing?" are recognised from their words, in English, Spanish and Spanglish, and done in about 20 ms through Windows' media controls, with no model and no clicks. They work in whatever app is playing (Spotify, YouTube Music in a browser…) or the one named. The volume is Windows' own unless an app is named, then that app's in the mixer. "Play music" with nothing open opens the default player (`[media] default_app`, Spotify). The answer is a caption, not said over the music, except "what's playing?" (#76, closes #73).
- **Releases you can download.** Pushing a `vX.Y.Z` tag builds the programs on GitHub and publishes a release with a zip of the three programs, `Install.cmd` and the license, the zip's SHA-256, and the version's section of this changelog as notes. The tag has to match `Cargo.toml` and the changelog needs that section, or nothing is published. The build job can only read the repository, and the job that publishes builds nothing (#64, closes #63).
- **Opens with a click.** `wayfinder.exe --install` copies the programs to `%LOCALAPPDATA%\wayfinder\app\`, puts Wayfinder on the desktop and in the Start menu, and starts it, and `--uninstall` takes it away. The programs carry the logo of `docs/brand/` (solid up to 32 px, striped above) and the name Task Manager shows, and the settings window uses the logo too. Started again while it runs, as from a pinned shortcut, Wayfinder opens the settings window instead of a message box (#62, closes #61).
- A request cut short by the name while it was being thought about is kept for the next one, so "Wayfinder, no, the other window" knows what it corrects; a "no, …" then is about it, not about the answer before it (#59, closes #47).
- Whisper's Spanish prompt no longer ends with the stop word "Para.", which made a request that began with "Abre…" come out as "Para…"; it now ends with a request that opens something, and tests pin that a request starting with "Para…" is neither a stop nor a no (#58, closes #49).
- Steps planned ahead are dropped when a click, a key or a drag changed the window a lot, or brought up a new field before a step that types: a message meant for a chat that just opened no longer goes into the search box planned before (#57, closes #44).
- **A settings window** instead of opening `config.toml` in a text editor: every setting, the preferences, templates and the defaults, in the caption's look. Saving changes only the values that changed and keeps the file's comments (#56, closes #53).
- The first step of a task said without "do it" is planned during the 2 s that show the request, instead of after them: about 1 to 1.5 s sooner (#54, closes #50).
- **Finish without checking the result**, a menu option (off by default): a task may end right after its last step, without one more call to the model to see that it worked (#54, closes #52).
- `flash_attention` in `[llama]`: on an RX 6600 with Vulkan, `"off"` made a local task step 1.5 times as fast (8.9 s to 5.9 s). The README's new "How fast a step is" says why the prompt cache cannot help between steps with this model (#55, closes #51).

## 0.7.1 — 2026-12-20

- **A slip no longer stops a task** (#40, closes #41 and #42). When the model names a control that is not in the list, it is told so and chooses again. When a control is gone by the time it is used (a window still loading its results), the window is read again. Two slips in a row still stop the task.

## 0.7.0 — 2026-12-20 · Web-view apps, and using it by voice alone

- **Web-view apps are read whole and fast** (#37). Chat and mail apps built on a browser engine repeat their own accessibility tree dozens of times (33,000 controls for about 375 real ones). Repeated parts are skipped, so such a window is read in about 0.3 s instead of timing out. The list sent to the model keeps both ends of a long window: the newest messages and the text box.
- **Typing into web content works** (#37). The field gets the caret from a real click and the text from real keystrokes: setting its value through UI Automation never reached the page's editor.
- **A paused task listens to its name or the hotkey** (#38). "Sigue" goes on, and anything else replaces the task. The step limit counts model calls, not the steps planned ahead.
- **Sends are confirmed by voice, with a clear turn** (#39). The question is ready the moment it is asked, and a two-note tone marks when to answer. If nothing is heard, it asks once more, and "Wayfinder, sí" still sends after that.
- **Caption and voice come together** (#39): a spoken reply is shown the moment its voice begins, like subtitles.
- **The name works at any moment** (#39). During a task it does what Shift does, and the task keeps its thread. While it thinks or answers, it cuts that short and listens.
- **Enter after typing a search runs the search** (#39) instead of being taken for a send.

## 0.6.0 — 2026-12-20 · After the first guided test

A session of live tests on a real desktop, each problem fixed in its own pull request.

- **Apps come to the front** (#30). An app it opens is brought forward even when the name, not a key press, started the request, and an app already open is reused. Settings comes forward too when a page opens in it (#36).
- **Stopping, Shift and confirmations do what they say** (#31). "Para, para" stops a task, a held Shift is push-to-talk, and Shift works while a risky step waits for your click.
- **Fewer steps** (#32). The model plans up to 8 steps at once and types text as keys ("12*8=" in Calculator). It also reads what text boxes hold, and opens Settings on the page asked for. A task that is only "go there" ends there.
- **One language for everything** (#33). The menu's language sets the captions, what Whisper listens for, and the replies and their voice. The voice menu offers female and male voices, local and online.
- **Every monitor, stubborn windows, sends by voice** (#34):
  - A question about the screen sees each monitor, with blocked and private windows painted black.
  - A window whose tree cannot be read in one go is read control by control.
  - A send is read back and confirmed by voice.
- **Lessons step by step, across windows** (#35). Every click is yours. Once you click, it points at the next control, opening apps and switching windows itself.

## 0.5.0 — 2026-12-20 · Does it by default

- **Requests are done unless you ask to be taught** (#24): "where is the history?" opens it, and "explain to me how…" points.
- **Shift during a task** (#25): it listens, then stops the task or adds what you said.
- **A steadier microphone** (#26, #28). Stream errors are logged at most once a minute, and the microphone is opened again when a headset drops and comes back.
- **The README says what it does and does not do** (#27).
- **Glass caption** (#29): frosted glass that keeps its contrast over any background, and the caption's style and size in the menu.

## 0.4.0 — 2026-12-19 · More than pointing

- **Does what is asked without "do it"** (#13). Commands are done, including opening apps from the Start menu and pressing shortcuts; questions are shown.
- **Answers in words** about what a window shows (#14), and **follow-ups** for five minutes (#15).
- **Switches to open windows and scrolls** during a task (#16), and **drags** one control onto another (#20).
- **Preferences** it keeps in mind on every request (#17).
- **Numbered rings and window tours** (#18), and **the speed of the steps**, with its own cursor (#19).
- **Answers about another window or the whole screen** (#21).
- **Model tiers** (#22): Claude Sonnet 5.5 as the careful one, and a think toggle.
- A fix for element names the model writes with their kind (#23).

## 0.3.0 — 2026-12-19 · Do it, the name, VMs and a voice

- **Do it** (#6): tasks carried out step by step behind a safety gate. Your input pauses it, Esc stops it, and risky steps wait for your own click.
- **The wake word** (#7): say its name, heard by a tiny model that only knows the name.
- **Hyper-V VMs** (#8): the windows inside a VM, read and used through a guest agent over a Hyper-V socket.
- **Spoken answers** (#9) in the language picked in the menu (#10), with Windows' voices or Kokoro, said a sentence at a time (#12).
- **Claude models** in the Model menu, through the Anthropic API, as an option (#11).

## 0.2.0 — 2026-12-19 · A resident app

- **Renamed to Wayfinder** (#3), with the assistant's name as a setting.
- **Tray app** (#4): an icon, a hotkey, spoken requests written down by Whisper, and a model picker.
- **Lessons and a session log** (#5): it learns where things are from your clicks and corrections, on this computer only.

## 0.1.0 — 2026-12-19 · Teach me

- **Teach me from the command line** (#1). It reads the window's accessibility tree and asks a local model (Holo3.1-4B in llama.cpp) which control answers the request; when the list is not enough, it asks with a screenshot.
- **The overlay** (#2): a ring and a label on what to use, and a status pill.
