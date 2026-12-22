# SPDX-License-Identifier: AGPL-3.0-or-later
# Opens one URL in a WebKitGTK view (the engine wry uses on Linux) and
# runs until killed. Run under xvfb-run when there is no display.
import sys
import gi
gi.require_version("Gtk", "3.0")
gi.require_version("WebKit2", "4.1")
from gi.repository import Gtk, WebKit2

win = Gtk.Window()
win.set_default_size(1000, 700)
view = WebKit2.WebView()
win.add(view)
win.connect("destroy", Gtk.main_quit)
win.show_all()
view.load_uri(sys.argv[1])
Gtk.main()
