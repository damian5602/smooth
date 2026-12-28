# Plyline network printer support

Adapted from [Plyline Slicer 0.1.4](https://github.com/Plyline/Plyline-Slicer/tree/ba8a9635a1084db735123411698b2f1f0dd25e86/crates),
by Damian Owczarek. The printer-link and i18n sources in this directory are
licensed under [AGPL-3.0-or-later](LICENSE).

This local build uses the PrusaLink, Bambu Lab LAN, Creality OS, Duet and
Repetier-Server clients, with their camera and authentication helpers.
The manifests are standalone. The integration omits discovery, USB and
protocols already implemented by Smooth. HTTP proxying and redirects are
disabled. Disconnected sessions discard cached reports and incomplete
responses no longer imply that the printer is ready.

Smooth uses the status and camera APIs. Its Windows credential storage,
settings and polling live in the main workspace.
