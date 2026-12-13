// Ammonite Sounds: forwards window, workspace and overview events (with the
// window's on-screen x/y) and pointer motion to ammonite-soundd over a Unix
// datagram socket. No audio is produced in GNOME Shell itself.
// SPDX-License-Identifier: GPL-3.0-or-later
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Meta from 'gi://Meta';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';

const SCHEMA = 'com.webaugur.ammonite.sounds';
const FAST_MS = 25;
const SLOW_MS = 120;

export default class AmmoniteSoundsExtension extends Extension {
    enable() {
        this._settings = this.getSettings(SCHEMA);
        this._enc = new TextEncoder();
        this._sock = Gio.Socket.new(Gio.SocketFamily.UNIX, Gio.SocketType.DATAGRAM, Gio.SocketProtocol.DEFAULT);
        this._sock.set_blocking(false);
        this._addr = Gio.UnixSocketAddress.new(GLib.build_filenamev([GLib.get_user_runtime_dir(), 'ammonite-soundd.sock']));
        this._ids = [];
        this._timers = new Set();
        this._last = new Map();
        this._lastStart = 0;
        this._px = -1;
        this._py = -1;
        this._still = 0;
        this._ptrId = 0;
        this._ptrMs = 0;
        this._recent = 0;
        this._startDaemon();
        this._sendCfg();
        this._settingsId = this._settings.connect('changed', () => {
            this._sendCfg();
            this._updatePointer();
        });
        const d = global.display, wm = global.window_manager;
        this._conn(d, 'window-created', (_d, w) => this._onCreated(w));
        this._conn(d, 'notify::focus-window', () => this._onFocus());
        this._conn(wm, 'destroy', (_w, a) => this._win(a, 'window-close', 'window-close'));
        this._conn(wm, 'minimize', (_w, a) => this._win(a, 'window-minimize', 'window-minimized'));
        this._conn(wm, 'unminimize', (_w, a) => this._win(a, 'window-minimize', 'window-unminimized'));
        this._conn(wm, 'size-change', (_w, a, which) => {
            if (which === Meta.SizeChange.MAXIMIZE)
                this._win(a, 'window-maximize', 'window-maximized');
            else if (which === Meta.SizeChange.UNMAXIMIZE)
                this._win(a, 'window-maximize', 'window-unmaximized');
        });
        this._conn(wm, 'switch-workspace', (_w, from, to) => {
            const right = to > from;
            this._emit('workspace-switch', right ? 'desktop-switch-right' : 'desktop-switch-left', right ? 0.6 : -0.6, 0.5);
        });
        this._conn(Main.overview, 'showing', () => this._emit('overview', 'overview-show', 0, 0.5));
        this._conn(Main.overview, 'hiding', () => this._emit('overview', 'overview-hide', 0, 0.5));
        this._updatePointer();
    }

    disable() {
        for (const [obj, id] of this._ids)
            obj.disconnect(id);
        this._ids = [];
        for (const id of this._timers)
            GLib.source_remove(id);
        this._timers.clear();
        if (this._ptrId)
            GLib.source_remove(this._ptrId);
        this._ptrId = 0;
        if (this._settingsId)
            this._settings.disconnect(this._settingsId);
        this._settingsId = 0;
        this._settings = null;
        try {
            this._sock?.close();
        } catch (e) {}
        this._sock = null;
        this._addr = null;
    }

    _conn(obj, sig, fn) {
        this._ids.push([obj, obj.connect(sig, fn)]);
    }

    _send(line) {
        if (!this._sock)
            return;
        try {
            this._sock.send_to(this._addr, this._enc.encode(line), null);
        } catch (e) {
            this._startDaemon();
        }
    }

    _startDaemon() {
        const now = GLib.get_monotonic_time();
        if (this._lastStart && now - this._lastStart < 10000000)
            return;
        this._lastStart = now;
        try {
            Gio.Subprocess.new(['systemctl', '--user', 'start', '--no-block', 'ammonite-soundd.service'],
                Gio.SubprocessFlags.STDOUT_SILENCE | Gio.SubprocessFlags.STDERR_SILENCE);
        } catch (e) {
            console.warn('ammonite-sounds: ' + e.message);
        }
    }

    _sendCfg() {
        const s = this._settings;
        const b = k => (s.get_boolean(k) ? '1' : '0');
        this._send('cfg enabled=' + b('enabled') + ' theme=' + s.get_string('theme') +
            ' vol=' + s.get_double('volume').toFixed(3) + ' spatial=' + b('spatial-panning') +
            ' whoosh=' + b('mouse-whoosh-enabled') + ' intensity=' + s.get_double('mouse-whoosh-intensity').toFixed(3) + ' tone=' + s.get_double('mouse-whoosh-tone').toFixed(3) +
            ' invlr=' + b('invert-lr') + ' invud=' + b('invert-ud'));
    }

    _metaWindow(o) {
        if (!o)
            return null;
        if (o instanceof Meta.Window)
            return o;
        return o.meta_window ?? (o.get_meta_window ? o.get_meta_window() : null);
    }

    _normal(w) {
        if (!w || w.skip_taskbar)
            return false;
        const t = w.get_window_type();
        return t === Meta.WindowType.NORMAL || t === Meta.WindowType.DIALOG || t === Meta.WindowType.MODAL_DIALOG;
    }

    // x: -1 (left) .. +1 (right); y: 0 (top) .. 1 (bottom), relative to the window's monitor.
    _position(w) {
        const r = w.get_frame_rect();
        let mi = w.get_monitor();
        if (mi < 0)
            mi = global.display.get_primary_monitor();
        const g = global.display.get_monitor_geometry(mi);
        if (!g || g.width <= 0 || g.height <= 0)
            return [0, 0.5];
        const x = ((r.x + r.width / 2 - g.x) / g.width) * 2 - 1;
        const y = (r.y + r.height / 2 - g.y) / g.height;
        return [Math.max(-1, Math.min(1, x)), Math.max(0, Math.min(1, y))];
    }

    _win(o, key, name) {
        const w = this._metaWindow(o);
        if (!this._normal(w))
            return;
        const [x, y] = this._position(w);
        this._recent = GLib.get_monotonic_time();
        this._emit(key, name, x, y);
    }

    _onCreated(w) {
        if (!this._normal(w) || Main.layoutManager._startingUp)
            return;
        this._recent = GLib.get_monotonic_time();
        const id = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 60, () => {
            this._timers.delete(id);
            if (w.get_compositor_private())
                this._win(w, 'window-open', 'window-new');
            return GLib.SOURCE_REMOVE;
        });
        this._timers.add(id);
    }

    _onFocus() {
        const w = global.display.focus_window;
        if (!this._normal(w) || GLib.get_monotonic_time() - this._recent < 300000)
            return;
        const [x, y] = this._position(w);
        this._emit('window-focus', 'window-switch', x, y);
    }

    _emit(key, name, x, y) {
        const s = this._settings;
        if (!s || !s.get_boolean('enabled') || (key && !s.get_boolean(key)))
            return;
        const now = GLib.get_monotonic_time();
        if (now - (this._last.get(name) ?? 0) < 80000)
            return;
        this._last.set(name, now);
        this._send('play ' + name + ' ' + x.toFixed(3) + ' ' + y.toFixed(3));
    }

    // Pointer is polled only while the whoosh is on: 25 ms while moving,
    // 120 ms after ~1 s still. Samples are sent only when the pointer moved.
    _updatePointer() {
        const s = this._settings;
        const want = s && s.get_boolean('enabled') && s.get_boolean('mouse-whoosh-enabled');
        if (want && !this._ptrId) {
            this._schedulePointer(FAST_MS);
        } else if (!want && this._ptrId) {
            GLib.source_remove(this._ptrId);
            this._ptrId = 0;
        }
    }

    _schedulePointer(ms) {
        this._ptrMs = ms;
        this._ptrId = GLib.timeout_add(GLib.PRIORITY_DEFAULT, ms, () => this._pollPointer());
    }

    _pollPointer() {
        const [x, y] = global.get_pointer();
        if (x !== this._px || y !== this._py) {
            this._px = x;
            this._py = y;
            this._still = 0;
            const g = global.display.get_monitor_geometry(global.display.get_current_monitor());
            if (g && g.width > 0 && g.height > 0)
                this._send('ptr ' + x + ' ' + y + ' ' + g.x + ' ' + g.y + ' ' + g.width + ' ' + g.height);
            if (this._ptrMs !== FAST_MS) {
                this._ptrId = 0;
                this._schedulePointer(FAST_MS);
                return GLib.SOURCE_REMOVE;
            }
        } else if (++this._still === 40 && this._ptrMs !== SLOW_MS) {
            this._ptrId = 0;
            this._schedulePointer(SLOW_MS);
            return GLib.SOURCE_REMOVE;
        }
        return GLib.SOURCE_CONTINUE;
    }
}
