# Changes

What is under a version here becomes the text of its release, and what the program shows before it updates. So it is written for
those who use Smooth: what they will notice, in plain words.

## Unreleased

### Fixed

- Launch step-aside now happens only for packaged apps proven to need it (Muse), not every
  packaged app: MSI Centre and friends launch normally again. After a step-aside, Smooth
  verifies Explorer's taskbar is really hidden and retries until it is, instead of sometimes
  leaving two taskbars.

### Added

- Dynamic island (Settings → Bar, off by default): the pill can live at the top centre of the
  screen instead of in the bar, carrying the same music, lyrics, notifications, volume and
  timers. It is the same pill in a new place — no extra process, no polling, and it still
  steps aside for full-screen games.

### Changed

- Design tokens now drive the shell: one 4px spacing ramp, one type scale, semantic colour roles
  (good/warn/bad checked for contrast on light and dark surfaces), shared hover/focus state layers
  with a 2px keyboard focus ring, and the existing spring set as named motion tokens with
  reduced-motion covering every one. No new polling, no idle cost.

### Fixed

- Launching a packaged app now steps Smooth aside first — overlays vanish, the tray host and
  keyboard hook stop, the real taskbar returns — then launches, and takes over again seconds
  later. Some packaged apps never surface while Smooth is in the way at all, not even from a
  desktop double-click; this leaves the user a way in regardless.

- Packaged apps are launched through their desktop shortcut handed to Explorer, replicating a desktop
  double-click for apps that refuse every other door; the shortcut is created if missing and carries
  the app's own icon. An existing desktop shortcut is never rewritten, and if that one attempt shows
  no window Smooth stops instead of hammering every other launch door, so the desktop shortcut keeps
  working as a way in.
- Packaged-app default verb now tries the menu offset and the "open" verb string with a real owner
  window and invoke point, logging each step; a null verb was rejected outright.
- Minimise flight target is inset from the screen edge and every answer is debug-logged, so a bottom
  bar answers like a top bar.
- Minimising with a window's own minimise button now flies it to its bar icon too, even when the
  window was maximised and covering the bar; before, the icon registry was emptied while the bar was
  kept off, so the window flew to the default place.

### Fixed

- Packaged-app launch tries the shell item's default verb first (menu populated before invoking, as a
  double-click does) and each door is verified for 2.5 seconds instead of 5, so a failing launch
  sequence finishes sooner. The debug log now names the window that makes a full-screen game "present".

- Launching a packaged app from the bar or search now believes it only once a window actually shows. The
  pinned shortcut is tried first, as Explorer does, then activation, the Apps folder and the program behind
  the name, each checked for a visible window before the next is tried, including the app's own declared protocol
  (a bare protocol link is how some packaged apps surface) and a foreground grant for the new process — a tray-hidden single-instance app
  that accepted activation but showed nothing no longer leaves the click doing nothing. A hidden window the
  app already owns is surfaced directly first, and the package's own executable is started as a further
  door, with a foreground grant before every attempt. Where no shortcut file stands for the app, one carrying
  its app id is made and opened, as a taskbar pin's shortcut works, and the shell item's own open verb is
  tried too. Repeated clicks while a launch is still walking its doors no longer start rival launch
  sequences for the same app.
- Returning to a full-screen game at a different resolution no longer drops back to minimised about a second
  later: the display-mode change no longer triggers an overlay rebuild over the game, step-aside holds through
  the nobody-in-front moment, and nothing periodic touches windows, the taskbar or the keyboard hook while a
  game is present.

- Alt+Tab with a full-screen game running is Windows' own again, in both directions, exactly as stock: while a
  game exists, even minimised, Smooth does not intercept Alt+Tab or fight the display-mode change with repeated
  activation. Clicking the game's bar icon switches once, natively. The bar's windows also leave before a game
  comes forward and are never raised over it, and stepping aside does not end while the game is still in front,
  so a game that has just come back is not minimised again a second later.

### New

- Experiment: a voice pill while you are in a Discord voice call, muted or not (Settings, Bar, Voice pill, off by
  default). It says whether the microphone is live or muted, and a click mutes it. Who is speaking is not shown:
  Discord only tells registered apps the user has authorised.
- The pill's cover art wears a ring showing how far through the track it is, and the lyric line in the bar has its
  own switch (Settings, Bar).
- Quick settings gains microphone mute, a camera switch and a power-mode tile that steps Efficiency, Balanced,
  Performance. Night light still opens the Windows switch; Windows offers no way to flip it directly.

- Experiment, off by default (Settings, Bar, Animate from bar icons): windows minimise to and restore from their bar icon.

- Optional synced lyrics in the pill and player, from LRCLIB. Off by default.
- A Bluetooth device that has just connected shows in the pill with its battery.
- Custom JSON metric widgets: up to twelve readings from files or HTTPS addresses, on their own island and panel.
- A wireless mouse on a 2.4 GHz dongle shows its battery beside the laptop's in the status island. Logitech, Razer and the
  Pulsar/ATK/Lamzu family of receivers are asked directly; nothing is shown when no mouse answers. There is a switch under
  *Settings → Bar*.
- Search understands `focus 25` and unit conversions such as `10 km to miles`.

### Fixed

- Pinned apps start through their pinned shortcut itself, exactly as Explorer starts them, arguments and working
  directory included. Apps whose shortcut is a stub launcher (it hops and nothing opens when started by name)
  open properly again.

- Win+V opens what you copied even when remembering copies is switched off; before, the key fell through to
  Windows, whose clipboard panel is tied to the hidden taskbar, and nothing opened. Win+M minimises everything,
  Win+Shift+M brings it back, and Win+N opens the home panel with notifications and calendar, for the same reason.
- Returning to a full-screen game at another resolution (a 2560x1440 game on a 2560x1600 screen) lands first try
  from Alt+Tab and from the bar icon alike: the switch now borrows the foreground rights of the window in front,
  switches the way Windows itself does, and keeps asking while the display mode settles.

- Minimised windows that run as administrator (Task Manager among them) come back from the bar again, and apps hidden
  to the tray or packaged as Store apps open from their bar icon instead of doing nothing.
- Disk, Memory and Processor stay together on the same side of the pill at every bar size. Switching Memory off and
  on no longer exiles it to the far end of the bar, and a file that already has it there is gathered back.
- Full-screen games get the keyboard entirely, whatever launcher they came from: native Alt+Tab, Win+R and Win+D in game.
- Alt+Tab back into a minimised full-screen game keeps asking until it is in front, instead of giving up after one dropped request.
- Returning to a full-screen game by clicking its bar icon works first try, repeatedly, in any order with Alt+Tab.
  Bringing a window forward is now always verified, not only when it was minimised, and full-screen windows are not
  given a minimise flight path.
- Win+D shows the desktop and brings the windows back while the taskbar is replaced.
- Win+R opens the Run dialog of Windows again while the taskbar is replaced, and typing `run` in search offers it too.
- New versions are only looked for when you click in Settings → About. Nothing is checked in the background and there is no
  download or install button; a newer version is integrated by rebasing this fork.
- Alt+Tab back into a fullscreen game that was minimised is retried until the game really has the keyboard, instead of
  sometimes needing a second or third try after a resolution change.

## 0.4.1

### Fixed

- Maximized windows end where the bar begins. The space for the bar was not kept before, so it covered their edge.
- Pinned programs like Steam and Proton VPN have their icon back, and open with a click.
- Icons of programs in the background stay in the list. Some of them, Proton VPN for one, were gone after a moment.
- Windows of programs that run as administrator come back when you click them on the bar.
- Pins keep the order they have on the Windows taskbar, also when some of the programs are open already.
- Smooth no longer closes right after its start on some versions of Windows when there are a few notifications.
- The bar no longer waits for the Windows taskbar to answer. That could make it hang, most of all on older versions of Windows 11.
- Events that repeat every month show all their dates, and "the second Tuesday" or "the last working day" are understood.

### Better

- Win+B goes to the icons of programs in the background. The arrow keys move between them, and Shift+F10 or the menu key opens their
  menu.

Most of this comes from people who found the cause or sent the fix. Thank you @sakazux, @sh-ayu, @pyrosensei, @pabloescobar-reborn,
@sivasaiboggu and @MortezaFp!

## 0.4.0

### New

- Win+V opens what you copied: texts, links, colours, files, and pictures large enough to see. Type to search, and Enter puts it
  right where you were typing. What you need often can be kept for good.
- A screenshot flies into the pill and waits there for a few seconds. Drag it into a chat or a folder, or point at it for a closer
  look and draw on it. It goes away by itself and stays in the list. If you would rather not see it, there is a switch under
  *Settings → Notifications*.
- Everything in the list can be dragged out into any program.

### Better

- The bar no longer comes out over a game or a video in full screen when the pointer gets to the edge of the screen.

## 0.3.1

### Better

- A program started from Start, from search or from the bar has the keyboard at once. Before, you often had to click into it first,
  most of all with browsers.

## 0.3.0

### New

- The menu of an app in Start and in search opens the location of its file, and uninstalls it after a question. Apps from the Store
  also have a way to their settings there.
- The menu of an app on the bar opens the location of its file too.

### Better

- Menus over a panel are frosted, so that the text under them no longer shines through.

## 0.2.0

The first version to download, and the first that can replace itself with the next one.

### New

- Smooth looks for new versions. The pill says when there is one, a click shows what is new, and one more click brings it. If the
  new version does not start, the old one takes its place again.
- Windows can be moved by dragging their preview out of the bar, also to another screen.
- The agents of T3 Code can speak up in the pill when they need an answer. It is off until you switch it on under Notifications.
- Apps found by searching can be pinned to Start.

### Better

- Alt+Tab lays windows out wider than tall, so two or three of them are next to each other.
- A bar that hides comes back faster, and spreads out from where the pointer is.
- AI limits take less room: small rings on the bar, everything else after a click.

