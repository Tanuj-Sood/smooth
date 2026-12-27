# Smooth X WinRust pack (Phase 1 + 2)

One installer (`smoothxwinrust-setup.exe`), separate processes inside.
Smooth owns taskbar/Start/Alt+Tab/hooks/tray/genie/Muse-launch step-aside.
WinRust tools run beside it. Merging into one exe would rewrite WinRust's
process model and put every stabilised Smooth fix at risk for no RAM gain:
resident RAM is per-process either way.

## Included
Phase 1 (on-demand, ~0 resident): rust-explorer app-mode file manager,
wiztree disk map, photoview, rtaskmgr viewer (Speed page admin-gated upstream;
debloat.exe not shipped, so VBS/Defender switches stay unavailable), rs-du.
Phase 2: rust-settings (live wallpaper off by default; rs-wallpaper not
shipped), rs + rs-launcher file search on Alt+Space only
(`search.win_s=none`, `search.run=none`; Smooth search stays primary).

## Excluded forever
purge (irreversible app removal), topbar + ReShell (rival taskbar/hook/
GETMINRECT owner), mods/store (guest code), SYSTEM auto-update (manual
rebase rule), silent debloat, wintools IFEO bundle, rust-explorer shell
mode (Phase 3: Explorer stops being shell; biggest RAM saving, biggest
break risk for Muse launch/Alt+Tab/tray/desktop).

## Install / rollback
Per-user `%LOCALAPPDATA%\Programs\Smooth`, no admin, no services, no IFEO,
no HKLM, no auto-update. Previous files backed up to `backup\`.
`--rollback` restores them and removes `tools\`. Smooth config untouched.
Windows Search disable + rs SYSTEM boot tasks are NOT done by this pack;
they need explicit approval + restore point (Phase 2 service step).

## Licences
Smooth GPL-3.0. WinRust taken under MIT (see pack/THIRD-PARTY.md);
separate exes, mere aggregation, notices shipped in `licences\`.

## RAM measure plan (MSI, working set + private, never mixed)
Baseline Smooth ~115 MB WS. Phase 1 expect ~0 resident change.
Phase 2 search index ~53-57 MB resident if service approved; measure
SearchHost/Windows Search before/after. Test matrix: Rocket League
Alt+Tab/bar, Muse pinned/search/desktop, Win+R/D/V/M/N, minimise
bottom/top, genie, Discord pill, mouse battery, sleep/wake, reboot,
uninstall rollback, Defender scan.
