# Security Policy

## Supported versions

Only the latest release receives security fixes.

## Known limitations

- **Running as administrator.** GameFocus always runs with administrator rights: it closes and starts programs that may
  run with them, and reads how other programs were started. It is installed in `Program Files`, which only
  administrators can change, and it loads DLLs only from System32, so a DLL put next to it isn't picked up. Programs
  that ran without administrator rights are started again without them, with the rights of the signed-in user's
  desktop.
- **Settings in the user profile.** The lists, the launches of the closed apps and the settings are kept in
  `%LOCALAPPDATA%\GameFocus`, which the user's own programs may write to.
- **Changes to Windows, when turned on.** Free memory for games empties the working sets of all other processes and
  flushes the file cache; Pause Windows Update during games writes the pause to `HKLM` and restarts the Update
  Orchestrator service. Both are off by default; the pause lasts a day at most should GameFocus not resume it.
- **Single-instance objects.** The named events that ask GameFocus to show its window or to quit (used by the
  installer) can be signaled by any program of the same Windows session with administrator rights.

## Reporting a vulnerability

Please **do not** open a public issue.
Use [private vulnerability reporting](https://github.com/iRingil/game-focus/security/advisories/new) instead.

Include the app version, steps to reproduce, and the potential impact.
This is a solo-maintained project; reports are handled on a best-effort basis.
