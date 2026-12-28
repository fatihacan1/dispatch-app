0.2.64
- **On the Mac, a click on the Dock icon brings the window back** after you closed it. Until now only the icon in the menu bar did.
- **Another account shows at once.** After a sign-in, a sign-out or a switch, Dispatch reads the account again instead of showing the old one for up to a minute. "Use another account" for Antigravity now really signs the old one out first.
- **Messages from a schedule** say "Scheduler" with a clock instead of "Local AI", and fold to the title of the schedule.
0.2.63
- **Running tools are bright in the panel, the others are faded.** It was the wrong way round. Under each one that is off stands "Start", so you see that you can click it.
- **The panel has a second picture:** a craftsman takes a tool from the wall by lantern light. Each time you open the panel, the pictures roll on by one.
0.2.62
- **Every tool has its own place in the panel.** Start one and its icon drops out of its place and lands in the line at the bottom; stop it and it comes back to the same place. Nothing moves across anything else any more.
- **A tool you close in the line lifts out where it stood,** and the others close the gap after it.
- **The panel says what it does.** One sentence instead of "Start" on every row, larger icons, and under each tool whether it is starting, running or did not start. With many tools the list scrolls.
- **Pinned servers stay where they are in the list** instead of jumping to the top.
0.2.61
- **Tools and servers have a place of their own.** The line at the bottom holds the servers you pinned and the tools that run. "All" opens a panel with everything else in one plain list, a search on top. Folders are gone; drag a tool to change the order.
- **Where a tool stands says whether it runs.** Start one and it flies down into the line; stop it and it flies back up. One that could not start goes back and says so.
- **Pin the servers you use.** Up to five stand in the line, beside up to seven running tools; the others are one press away.
- **Moving your settings to another computer no longer ends the sign-ins of your connected apps.** Both computers used the same sign-in, and each renewal cancelled the other's. Every computer now signs in once for itself.
0.2.59
- **Bellyflop puts longer text in at once.** Typed letter by letter, a touch of the mouse left half a message behind. What was on your clipboard is there again afterwards.
- **Bellyflop reads WhatsApp's own buttons and fields.** Until now it guessed them from a picture and got names wrong.
- **Any provider can be Bellyflop's helper or look at its pictures:** Antigravity, OpenCode, Qoder, Gemini and Copilot beside Claude, Codex and your own. When one cannot answer, it says why.
- **Claude's limits are asked for every three minutes instead of every minute,** and Dispatch waits as long as Claude asks it to. "Rate limited" no longer stands under numbers that are still fresh.
- **Dispatch is open source under the AGPL-3.0.** You can use it at work too.
0.2.58
- **Automations have a new page.** The day in order: what is done, what runs now, what comes next, and what needs you on top. Choose one to see its last runs and how long each took.
- **Dispatch now knows when an automation is finished.** Until now it only noted that the task was sent. A run that breaks off says why and can be started again with one press, also one that was planned only once.
- **An automation can be changed.** The form says when it runs first and tells you when a time cannot be right.
0.2.57
- **API keys of your own AI servers are saved again.** Dispatch said "This computer cannot store API keys securely" for every key. They are now kept encrypted: with the Keychain on the Mac, with Windows' own protection on Windows. A key from an older version that can no longer be read has to be entered once more; Dispatch says so.
- **A saved server can be edited as a whole.** Edit opens it with its name, address, key and all of its models, also when the server does not answer or the old key is refused. A new key reaches every model of that server at once.
- **Adding models no longer loses the ones you had.** Type one ID or several with commas, and they join what is ticked. A model of the same name on another server is no longer overwritten; the list shows where it is.
0.2.56
- **The question before an agent uses a server has a window of its own:** the server, the whole command, and three clear answers: Deny, Always on this server, Allow. A click beside it no longer denies by accident, and the oldest question comes first.
- **It reaches the phone too.** Until now a phone heard nothing, and the agent waited without a word. It comes as a notification and as a window; Face ID guards it where you turned that on.
- **After a change of project its own questions are asked,** not those of the project before.
0.2.55
- **A new Windows computer needs nothing prepared.** Codex comes with its own installer. Where OpenCode, Gemini, Copilot, Qoder, web search or a skill needs Node.js, Git or Python, Dispatch fetches it into its own folder, without administrator rights. What was just installed is found without a restart.
- **Bypass is there when you choose it.** On a new computer Claude asked a hidden question first, and after a restart the window showed the mode of the old conversation. The window and the terminal now say the same, and the other modes of Claude change also while it works.
- **The strongest and newest models are on top** for Claude, Codex and Antigravity; older ones follow below. Which models there are still comes from the programs themselves. A new boss starts with the model for everyday work, not with the dearest one.
- **All access modes stand in one line** in the model menu, in every language.
0.2.54
- **The boss draws a small diagram or chart when it says more than words,** for example after research with numbers to compare. Short answers and lists stay as they are.
- **The phone learns that the boss works also while a notice waits on its screen,** so its stop button stays (with the phone app 1.0.24).
- **Notifications on the iPhone can have Dispatch's own sound.** Who runs the push function in an own Supabase project deploys it once more.
0.2.53
- **On a Mac, Dispatch answers clicks while another app keeps the graphics card busy.** It waited for the card before every picture, and until then no click was taken: with a 3D render running the window stood still for seconds. It waits beside the window now. The picture itself can still come slower.
- **A new phone is let in by you.** After the code is scanned, the computer asks whether this phone may connect. Without your yes it gets nothing; after ten minutes without an answer the code is gone.
- **On a Mac a notice says when macOS closes a project folder to Dispatch**, instead of agents failing without a word.
- **Ready for the next version of the phone app:** see what changed in the project file by file, stop the boss from the chat, and connect apps with the sign-in on the phone.
0.2.52
- **Films and sounds play on the phone, with its next version (1.0.21).** A film in the chat shows its first picture; a tap plays it. It comes straight from this computer over the encrypted line while it plays: nothing is uploaded. On a Mac a large film is made smaller for the way first; the small copy goes after a day.
- **Pictures of the chat stay on the phone**, so they are there at once, and leave it with a new chat or when the project is closed.
0.2.51
- **The phone can do more, with its next version (1.0.21).** It switches the account of Claude and Codex, starts a new chat, and shows the questions that stop an agent in the middle of the screen: whether to trust a folder, and whether to copy a chat to the other account. Answered on the computer, the question goes away on the phone, and the other way round.
- **An answer from the phone never lands on the wrong question.** When the line breaks or a button is tapped twice, the same wish is done once, and an answer that comes late does not answer the next question.
- **Pictures an agent shows in the chat are there on the phone too**, also older ones.
0.2.50
- **The effort is a slider, and every level is a scene of its own.** Still water, crossing currents, comets, lightning, the fire of a rocket. Drag the knob, or click the bar or a name; a new level breaks out of the knob as a ring. The effort changes when you let go, not on the way. The form of a new agent has the same slider.
- **Menus are darker than what lies behind them.** Menus, small windows and notices had the same grey as the messages and ran into them. They are nearly black now.
- **The access has no long bar behind it any more**; only the chosen one is filled.
- **The terminal of an agent fills its whole space on a Mac.** Programs were started deaf to the size of their terminal, so Claude drew in a corner and left the rest empty. Now it follows the window. A terminal you open also shows the screen as it is at once, with no lines run together.
- **Letters stay in their place in the terminal.** After an emoji, a Japanese letter or a sign like ✻ the rest of the line stood one cell too far to the left.
- **Agents keep to the one simulator you see.** Its note tells them to run apps there and to start no second one in the background without a reason.
0.2.49
- **The phone shows the folders you opened before.** The project menu and "Open folder" on the phone had no history, because the computer never sent it. The last folders are listed there now, and one tap opens one on the computer. A folder that is open already, or is gone, is left out. This needs the new phone app (1.0.20).
0.2.48
- **The message box carries two small dials.** Its line rises, draws a dial and goes on: effort on the left, how full the conversation is on the right, the model and the access between them. Click one to change it; rest the pointer on the right one for all the numbers of the context. The box itself stays as empty as it was.
- **You can turn them off.** Settings, Appearance, "Dials on the message box": the plain box comes back, with everything in the row over the chat.
- **Every effort and every kind of access has a colour of its own**, in the menu, on the box and in the form of a new agent. Efforts flow through several colours, access has one; both move only while the agent works.
- **The row over the chat has room again.** Files and New chat are icons, and in a small window several live tools share one button.
- **Antigravity models that come in levels are one model with an effort**, instead of one line per level.
0.2.47
- **A message you sent no longer comes back at the end of the chat.** Text pasted from Windows is written down with other line breaks. The window then took the written message for another one, kept its own copy and put it last at every look.
0.2.46
- **On a Mac Dispatch sees Claude's questions again.** In a Mac's terminal Claude moves the cursor between two words instead of writing a space, and Dispatch read "Trust this folder?" as one long word. So it did not answer for a folder you had trusted, and the chat stayed closed. Questions about commands, sign-ins and plugins are read the same way and are fixed with it.
0.2.45
- **Claude's question before a long chat goes on is shown in Dispatch.** "Resuming it will use about 3% of your limit: resume, or start a new conversation?" stood in the terminal only. It now opens as a window, like the question about the account.
- **After an account switch you answer once.** Claude asks twice whether to copy the conversation; the second time Dispatch answers with what you just chose. A question no longer opens again because the window changed its size or Claude took a moment.
- **A copied conversation is followed reliably**, so the chat does not stay empty and the same question does not come back at the next start.
- **The phone shows how your servers are doing**, with the next version of the phone app: processor, memory, disk and the last deploys, read over SSH with the sign-in saved here. A saved password that no longer opens on this computer is said so.
0.2.44
- **Model, effort and access are one menu.** One button beside the agent's name says what is chosen and opens all three, so you can set them together; the menu stays open until you click away. The row above the chat has room again, and the button is there in a small window too.
- **The Mac no longer asks for screen recording again and again.** Every agent asked on its own; now all of them together ask at most once in twelve hours. If the switch is on already, macOS takes it only after Dispatch was quit and opened again, and the agents now say so.
- **The vault can be read on the phone**, with the next version of the phone app. Only reading: private and archived notes stay on the computer.
0.2.43
- **Notifications are short and say what matters.** The title says who and which project, the text is one line of at most 90 letters without Markdown, code or links. When the boss asks you something, the notification is that question; a long answer opens in the chat. The same for the notification of the computer when the boss finishes. An approval says that it waits for your OK, never the command itself.
0.2.42
- **Tools you added from a git folder update themselves too.** When Dispatch opens, each gets what is new on its branch before it starts, private repositories included. A folder with changes or commits of your own is left as it is. The switch "Update tools when Dispatch opens" under Extensions turns it off.
- **Simulator is in the Market.** An Android phone beside the chat, on Windows and on the Mac, with the iPhone on a Mac as before. On Windows one button installs Android; Android Studio is not needed.
0.2.41
- **The phone stays connected.** After about an hour the line to the phone could be shut without being opened again, and the desk stood as "Not reachable" until Dispatch was restarted. It now gets a fresh sign-in in time, and a line that is shut comes back within a second.
- **Diagrams are drawn to be read on a phone too**: fewer steps side by side and larger words.
0.2.40
- **Open a tool of this computer on your phone.** Edit the tool under Extensions and switch on "Open on my phone". It is off for every tool until you do. The page travels over the same end-to-end encrypted line as your chats and opens only after Face ID or the screen lock. Needs the next version of the phone app.
- **Diagrams in the chat reach the phone** as they are, with the next version of the phone app.
0.2.39
- **Every project has a simulator of its own.** Two projects can test at the same time, one on the iPhone and one on the Android phone, and the panel on the right shows the phone of the project you are in.
- **"Show live" in the chat** appears whenever an agent of your project uses the simulator, however it calls it.
