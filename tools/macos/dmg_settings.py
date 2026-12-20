# Settings of the macOS disk image, for dmgbuild (tools/macos/dmg.sh runs it):
#   dmgbuild -s tools/macos/dmg_settings.py -D app=<Folio.app> -D background=<background.tiff> \
#            -D icon=<folio.icns> "<volume name>" <out.dmg>
# Reference: https://dmgbuild.readthedocs.io/en/latest/settings/ (files, symlinks, icon, icon_locations,
# background, window_rect, icon_size, text_size, default_view; -D values arrive in `defines`).
#
# The window is Finder's. What is ours: the background picture (tools/folio-icons, `dmg-background`:
# 660x420 points, Retina TIFF), the window size, the icons' size and place, the link to Applications and the
# disk's icon. LICENSE and THIRD-PARTY-NOTICES.md are not on the disk: they are inside Folio.app
# (Contents/Resources, tools/macos/bundle.sh).
import os.path

app = defines["app"]
name = os.path.basename(app.rstrip("/"))

format = "UDZO"
files = [app]
symlinks = {"Applications": "/Applications"}
icon = defines["icon"]
background = defines["background"]

# ((x, y), (w, h)) with y counted from the bottom of the screen; the size is the picture's: 660x420 points.
window_rect = ((200, 200), (660, 420))
default_view = "icon-view"
icon_size = 104
text_size = 13
# Centres of the two icons, in points from the window's top left: the same as the arrow and the picture's
# layout (tools/folio-icons/src/dmg.rs, APP_CENTRE and APPLICATIONS_CENTRE).
icon_locations = {
    name: (182, 148),
    "Applications": (478, 148),
}
