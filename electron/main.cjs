const { app, BrowserWindow, ipcMain, Menu, Tray, globalShortcut, nativeImage, nativeTheme } = require('electron');
const path = require('node:path');
const fs = require('node:fs');
const { spawn } = require('node:child_process');
const readline = require('node:readline');

const APP_NAME = 'Canopy Audio';
const APP_ID = 'io.canopyaudio.desktop';
const AUTOSTART_ARG = '--autostart';
function isStartedViaAutostart() {
  if (process.argv.includes(AUTOSTART_ARG)) return true;
  if (process.platform === 'darwin') {
    try {
      const info = app.getLoginItemSettings();
      return Boolean(info.wasOpenedAsHidden || info.wasOpenedAtLogin);
    } catch {
      return false;
    }
  }
  return false;
}
if (process.platform === 'win32') {
  app.setAppUserModelId(APP_ID);
}
let mainWindow = null;
let tray = null;
let engineProc = null;
let engineLogStream = null;
let engineRestartTimestamps = [];
let engineRestartTimer = null;
let isQuitting = false;
let minimizeToTrayOnClose = true;
let nextRpcId = 1;
const pendingRpc = new Map();
let latestSnapshot = null;

// Enforce single instance — double-clicking the app again focuses the existing window
const gotLock = app.requestSingleInstanceLock();
if (!gotLock) {
  app.quit();
  process.exit(0);
}

app.on('second-instance', () => {
  showMainWindow();
});

function resolveEngineBinary() {
  const exeName = process.platform === 'win32' ? 'canopy-engine.exe' : 'canopy-engine';
  const candidates = [
    path.join(process.resourcesPath, 'bin', exeName),
    path.join(__dirname, '..', 'target', 'release', exeName),
    path.join(__dirname, '..', 'target', 'debug', exeName),
  ];
  for (const p of candidates) {
    if (fs.existsSync(p)) return p;
  }
  throw new Error(`canopy-engine binary not found. Searched:\n${candidates.join('\n')}`);
}

function resolveIconPath(filename) {
  const candidates = [
    path.join(process.resourcesPath, 'icons', filename),
    path.join(__dirname, '..', 'build', 'icons', filename),
  ];
  for (const p of candidates) {
    if (fs.existsSync(p)) return p;
  }
  return null;
}

function openEngineLog(dataDir) {
  try {
    fs.mkdirSync(dataDir, { recursive: true });
    const logPath = path.join(dataDir, 'engine.log');
    if (fs.existsSync(logPath)) {
      const st = fs.statSync(logPath);
      if (st.size > 512 * 1024) {
        fs.truncateSync(logPath, 0);
      }
    }
    if (engineLogStream) {
      try {
        engineLogStream.end();
      } catch {
        // ignore
      }
    }
    engineLogStream = fs.createWriteStream(logPath, { flags: 'a' });
    engineLogStream.write(`\n--- Canopy Audio engine start ${new Date().toISOString()} ---\n`);
  } catch {
    engineLogStream = null;
  }
}

function startEngine() {
  if (engineProc && !engineProc.killed) return;
  const binPath = resolveEngineBinary();
  const dataDir = app.getPath('userData');
  openEngineLog(dataDir);

  const proc = spawn(binPath, ['--data-dir', dataDir], {
    stdio: ['pipe', 'pipe', 'pipe'],
    windowsHide: true,
  });
  engineProc = proc;

  const rl = readline.createInterface({ input: proc.stdout });
  rl.on('line', (line) => {
    const trimmed = line.trim();
    if (!trimmed) return;
    let msg;
    try {
      msg = JSON.parse(trimmed);
    } catch {
      return;
    }

    if (typeof msg.id === 'number') {
      const entry = pendingRpc.get(msg.id);
      if (entry) {
        pendingRpc.delete(msg.id);
        if (msg.ok) entry.resolve(msg.result);
        else entry.reject(new Error(msg.error || 'Engine error'));
      }
      return;
    }

    if (msg.event) {
      if (msg.event === 'state-changed') {
        latestSnapshot = msg.payload;
        updateTrayState(msg.payload);
        updateThumbarButtons(msg.payload);
      }
      if (mainWindow && !mainWindow.isDestroyed()) {
        mainWindow.webContents.send(msg.event, msg.payload);
      }
    }
  });

  proc.stderr.on('data', (chunk) => {
    if (engineLogStream) {
      try {
        engineLogStream.write(chunk);
      } catch {
        // ignore
      }
    }
    if (!app.isPackaged) {
      process.stderr.write(chunk);
    }
  });

  proc.on('exit', (code, signal) => {
    if (engineLogStream) {
      try {
        engineLogStream.write(
          `--- Canopy Audio engine exited (code=${code}, signal=${signal}) ${new Date().toISOString()} ---\n`,
        );
      } catch {
        // ignore
      }
    }
    if (engineProc === proc) {
      engineProc = null;
    }
    for (const [, entry] of pendingRpc) {
      entry.reject(new Error('Engine process exited — restarting automatically'));
    }
    pendingRpc.clear();

    if (!isQuitting) {
      const now = Date.now();
      engineRestartTimestamps = engineRestartTimestamps.filter((ts) => now - ts < 60_000);
      if (engineRestartTimestamps.length < 5) {
        engineRestartTimestamps.push(now);
        const delayMs = 350 * engineRestartTimestamps.length;
        if (engineRestartTimer) clearTimeout(engineRestartTimer);
        engineRestartTimer = setTimeout(() => {
          engineRestartTimer = null;
          if (!isQuitting && !engineProc) {
            startEngine();
            void rpcCall('getPreferences')
              .then((prefs) => {
                registerGlobalHotkeys(prefs);
                applyTitleBarTheme(prefs?.themePreference);
              })
              .catch(() => {});
          }
        }, delayMs);
      }
    }
  });
}

function rpcCall(method, params = {}) {
  return new Promise((resolve, reject) => {
    if ((!engineProc || engineProc.killed || !engineProc.stdin.writable) && !isQuitting) {
      try {
        startEngine();
      } catch (err) {
        reject(err);
        return;
      }
    }
    if (!engineProc || engineProc.killed || !engineProc.stdin.writable) {
      reject(new Error('Canopy Audio engine is not running'));
      return;
    }
    const id = nextRpcId++;
    pendingRpc.set(id, { resolve, reject });
    const line = JSON.stringify({ id, method, params }) + '\n';
    engineProc.stdin.write(line, (err) => {
      if (err) {
        pendingRpc.delete(id);
        reject(err);
      }
    });
  });
}

function formatTrayStatus(snap) {
  if (!snap || snap.connectionState !== 'ready') {
    if (snap?.connectionState === 'connecting' || snap?.connectionState === 'handshaking') {
      return `${APP_NAME} · Connecting...`;
    }
    return `${APP_NAME} · Disconnected`;
  }
  const model = snap.identity?.modelName || 'Headphones';
  const bat = typeof snap.batteryPercent === 'number' ? `${snap.batteryPercent}%` : '—';
  let mode = 'Ready';
  if (snap.ncAsm?.kind === 'anc_full') mode = 'ANC';
  else if (snap.ncAsm?.kind === 'anc_wind') mode = 'Wind NR';
  else if (snap.ncAsm?.kind === 'ambient') mode = `Ambient ${snap.ncAsm.level}`;
  else if (snap.ncAsm?.kind === 'off') mode = 'Off';
  const saverTag = snap.batterySaver?.enabled ? ' · Battery Saver' : '';
  return `${model} · ${bat} · ${mode}${saverTag}`;
}

function emitShellAnnouncement(text, cue) {
  if (mainWindow && !mainWindow.isDestroyed()) {
    mainWindow.webContents.send('shell-announcement', { text, cue });
  }
}

function announceSnapshotNcAsm(snap) {
  const kind = snap?.ncAsm?.kind;
  if (kind === 'anc_full') emitShellAnnouncement('Noise canceling', 'anc_full');
  else if (kind === 'anc_wind') emitShellAnnouncement('Wind noise reduction', 'anc_wind');
  else if (kind === 'ambient') emitShellAnnouncement('Ambient sound', 'ambient');
  else if (kind === 'off') emitShellAnnouncement('Ambient sound control off', 'off');
}

function buildTrayMenu(snap) {
  const statusLabel = formatTrayStatus(snap);
  const kind = snap?.ncAsm?.kind;
  return Menu.buildFromTemplate([
    { label: statusLabel, enabled: false },
    { type: 'separator' },
    {
      label: 'Noise Canceling (ANC Full)',
      type: 'radio',
      checked: kind === 'anc_full',
      click: () =>
        void rpcCall('setNcAsm', { mode: { kind: 'anc_full' } })
          .then(() => emitShellAnnouncement('Noise canceling', 'anc_full'))
          .catch(() => emitShellAnnouncement('Setting not applied', 'error')),
    },
    {
      label: 'Wind Noise Reduction',
      type: 'radio',
      checked: kind === 'anc_wind',
      click: () =>
        void rpcCall('setNcAsm', { mode: { kind: 'anc_wind' } })
          .then(() => emitShellAnnouncement('Wind noise reduction', 'anc_wind'))
          .catch(() => emitShellAnnouncement('Setting not applied', 'error')),
    },
    {
      label: 'Ambient Sound (Level 20)',
      type: 'radio',
      checked: kind === 'ambient',
      click: () =>
        void rpcCall('setNcAsm', {
          mode: { kind: 'ambient', level: 20, focusOnVoice: false },
        })
          .then(() => emitShellAnnouncement('Ambient sound', 'ambient'))
          .catch(() => emitShellAnnouncement('Setting not applied', 'error')),
    },
    {
      label: 'Ambient Sound Off',
      type: 'radio',
      checked: kind === 'off',
      click: () =>
        void rpcCall('setNcAsm', { mode: { kind: 'off' } })
          .then(() => emitShellAnnouncement('Ambient sound control off', 'off'))
          .catch(() => emitShellAnnouncement('Setting not applied', 'error')),
    },
    { type: 'separator' },
    {
      label: 'Toggle Speak-to-Chat',
      type: 'checkbox',
      checked: Boolean(snap?.speakToChat?.enabled),
      click: () =>
        void rpcCall('toggleSpeakToChat')
          .then(() => rpcCall('getSnapshot'))
          .then((s) =>
            emitShellAnnouncement(
              s?.speakToChat?.enabled ? 'Speak-to-Chat on' : 'Speak-to-Chat off',
              s?.speakToChat?.enabled ? 'on' : 'disabled',
            ),
          )
          .catch(() => emitShellAnnouncement('Setting not applied', 'error')),
    },
    {
      label: 'Battery Saver Mode',
      type: 'checkbox',
      checked: Boolean(snap?.batterySaver?.enabled),
      click: () => {
        const nextEnabled = !Boolean(snap?.batterySaver?.enabled);
        void rpcCall('setBatterySaverMode', { enabled: nextEnabled })
          .then((s) =>
            emitShellAnnouncement(
              s?.batterySaver?.enabled
                ? 'Battery saver on'
                : 'Battery saver off. Previous settings restored',
              s?.batterySaver?.enabled ? 'on' : 'disabled',
            ),
          )
          .catch(() => emitShellAnnouncement('Setting not applied', 'error'));
      },
    },
    { type: 'separator' },
    { label: 'Open Canopy Audio', click: () => showMainWindow() },
    {
      label: 'Quit',
      click: () => {
        isQuitting = true;
        app.quit();
      },
    },
  ]);
}

let lastTrayKey = '';
let trayTimer = null;

function updateTrayState(snap) {
  if (!tray) return;
  const statusLabel = formatTrayStatus(snap);
  const key = `${statusLabel}|${snap?.ncAsm?.kind || ''}|${Boolean(snap?.speakToChat?.enabled)}|${Boolean(snap?.batterySaver?.enabled)}`;
  if (key === lastTrayKey) return;
  lastTrayKey = key;
  if (trayTimer) clearTimeout(trayTimer);
  trayTimer = setTimeout(() => {
    trayTimer = null;
    if (!tray) return;
    try {
      tray.setToolTip(statusLabel);
      tray.setContextMenu(buildTrayMenu(snap));
    } catch {
      // ignore transient Windows tray shell errors
    }
  }, 150);
}

function setupMacApplicationMenu() {
  if (process.platform !== 'darwin') return;
  const template = [
    {
      label: APP_NAME,
      submenu: [
        { role: 'about', label: `About ${APP_NAME}` },
        { type: 'separator' },
        { role: 'services' },
        { type: 'separator' },
        { role: 'hide', label: `Hide ${APP_NAME}` },
        { role: 'hideOthers' },
        { role: 'unhide' },
        { type: 'separator' },
        {
          label: `Quit ${APP_NAME}`,
          accelerator: 'Command+Q',
          click: () => {
            isQuitting = true;
            app.quit();
          },
        },
      ],
    },
    {
      label: 'Edit',
      submenu: [
        { role: 'undo' },
        { role: 'redo' },
        { type: 'separator' },
        { role: 'cut' },
        { role: 'copy' },
        { role: 'paste' },
        { role: 'selectAll' },
      ],
    },
    {
      label: 'View',
      submenu: [
        ...(!app.isPackaged
          ? [{ role: 'reload' }, { role: 'forceReload' }, { role: 'toggleDevTools' }, { type: 'separator' }]
          : []),
        { role: 'resetZoom' },
        { role: 'zoomIn' },
        { role: 'zoomOut' },
        { type: 'separator' },
        { role: 'togglefullscreen' },
      ],
    },
    {
      label: 'Window',
      submenu: [
        { role: 'minimize' },
        { role: 'zoom' },
        { type: 'separator' },
        { role: 'close' },
        { type: 'separator' },
        { role: 'front' },
      ],
    },
  ];
  Menu.setApplicationMenu(Menu.buildFromTemplate(template));
}

function setupTray() {
  const iconPath = resolveIconPath('tray.png') || resolveIconPath('32x32.png');
  let icon = iconPath ? nativeImage.createFromPath(iconPath) : nativeImage.createEmpty();
  if (process.platform === 'darwin' && !icon.isEmpty()) {
    icon = icon.resize({ width: 18, height: 18, quality: 'best' });
  }
  tray = new Tray(icon);
  tray.setToolTip(APP_NAME);
  tray.setContextMenu(buildTrayMenu(latestSnapshot));
  if (process.platform === 'win32') {
    tray.on('click', () => {
      if (mainWindow && mainWindow.isVisible() && mainWindow.isFocused()) {
        mainWindow.hide();
      } else {
        showMainWindow();
      }
    });
  }
}

function registerGlobalHotkeys(prefs) {
  globalShortcut.unregisterAll();
  if (!prefs?.hotkeys?.enabled) return;

  const cycle = String(prefs.hotkeys.cycleNcAsm || '').trim();
  if (cycle) {
    try {
      globalShortcut.register(cycle, () => {
        void rpcCall('cycleNcAsm')
          .then(() => rpcCall('getSnapshot'))
          .then((s) => announceSnapshotNcAsm(s))
          .catch(() => emitShellAnnouncement('Setting not applied', 'error'));
      });
    } catch {
      // ignore invalid or conflicting accelerator
    }
  }

  const stc = String(prefs.hotkeys.toggleSpeakToChat || '').trim();
  if (stc) {
    try {
      globalShortcut.register(stc, () => {
        void rpcCall('toggleSpeakToChat')
          .then(() => rpcCall('getSnapshot'))
          .then((s) =>
            emitShellAnnouncement(
              s?.speakToChat?.enabled ? 'Speak-to-Chat on' : 'Speak-to-Chat off',
              s?.speakToChat?.enabled ? 'on' : 'disabled',
            ),
          )
          .catch(() => emitShellAnnouncement('Setting not applied', 'error'));
      });
    } catch {
      // ignore invalid or conflicting accelerator
    }
  }
}

function showMainWindow() {
  if (!mainWindow || mainWindow.isDestroyed()) {
    createMainWindow();
    return;
  }
  if (mainWindow.isMinimized()) mainWindow.restore();
  mainWindow.show();
  mainWindow.focus();
}

function applyTitleBarTheme(themePref) {
  const normalized = themePref === 'dark' || themePref === 'light' ? themePref : 'system';
  if (nativeTheme.themeSource !== normalized) {
    nativeTheme.themeSource = normalized;
  }
  if (!mainWindow || mainWindow.isDestroyed() || process.platform !== 'win32') return;
  const isDark =
    normalized === 'dark' || (normalized !== 'light' && nativeTheme.shouldUseDarkColors);
  try {
    mainWindow.setTitleBarOverlay({
      color: '#00000000',
      symbolColor: isDark ? '#d4d8e0' : '#181b22',
      height: 36,
    });
  } catch {
    // ignore on platforms without titleBarOverlay
  }
}

function logShell(message) {
  if (!engineLogStream) return;
  try {
    engineLogStream.write(`[shell ${new Date().toISOString()}] ${message}\n`);
  } catch {
    // ignore log write errors
  }
}

let thumbarIconCache = new Map();
let lastThumbarKey = '';
let thumbarRetryTimer = null;
let thumbarRetryCount = 0;
let thumbarOptimisticPlaying = null;
let thumbarOptimisticPlayingTimer = null;
let thumbarOptimisticAnc = null;
let thumbarOptimisticAncTimer = null;
let thumbarOptimisticSaver = null;
let thumbarOptimisticSaverTimer = null;
let thumbarPulseButton = null;
let thumbarPulseTimer = null;
let latestThemePref = 'system';

function loadThumbarIcon(filename) {
  if (thumbarIconCache.has(filename)) {
    return thumbarIconCache.get(filename);
  }
  const fullPath = resolveIconPath(filename);
  const img = fullPath ? nativeImage.createFromPath(fullPath) : nativeImage.createEmpty();
  thumbarIconCache.set(filename, img);
  return img;
}

function setOptimisticPlaying(nextPlaying) {
  thumbarOptimisticPlaying = nextPlaying;
  if (thumbarOptimisticPlayingTimer) clearTimeout(thumbarOptimisticPlayingTimer);
  thumbarOptimisticPlayingTimer = setTimeout(() => {
    thumbarOptimisticPlayingTimer = null;
    thumbarOptimisticPlaying = null;
    updateThumbarButtons(latestSnapshot, true);
  }, 1600);
}

function setOptimisticAnc(nextKind) {
  thumbarOptimisticAnc = nextKind;
  if (thumbarOptimisticAncTimer) clearTimeout(thumbarOptimisticAncTimer);
  thumbarOptimisticAncTimer = setTimeout(() => {
    thumbarOptimisticAncTimer = null;
    thumbarOptimisticAnc = null;
    updateThumbarButtons(latestSnapshot, true);
  }, 3000);
}

function setOptimisticSaver(nextEnabled) {
  thumbarOptimisticSaver = nextEnabled;
  if (thumbarOptimisticSaverTimer) clearTimeout(thumbarOptimisticSaverTimer);
  thumbarOptimisticSaverTimer = setTimeout(() => {
    thumbarOptimisticSaverTimer = null;
    thumbarOptimisticSaver = null;
    updateThumbarButtons(latestSnapshot, true);
  }, 9000);
}

function pulseThumbarButton(which) {
  thumbarPulseButton = which;
  if (thumbarPulseTimer) clearTimeout(thumbarPulseTimer);
  updateThumbarButtons(latestSnapshot, true);
  thumbarPulseTimer = setTimeout(() => {
    thumbarPulseTimer = null;
    thumbarPulseButton = null;
    updateThumbarButtons(latestSnapshot, true);
  }, 240);
}

function predictNextAncKind(currentKind) {
  if (currentKind === 'anc_full' || currentKind === 'anc_wind') return 'ambient';
  if (currentKind === 'ambient') return 'off';
  return 'anc_full';
}

function updateThumbarButtons(snap, force = false) {
  if (process.platform !== 'win32') return;
  if (!mainWindow || mainWindow.isDestroyed() || !mainWindow.isVisible()) return;

  const isReady = snap?.connectionState === 'ready';
  const livePlaying = snap?.playback?.isPlaying === true;
  if (thumbarOptimisticPlaying !== null && livePlaying === thumbarOptimisticPlaying) {
    thumbarOptimisticPlaying = null;
    if (thumbarOptimisticPlayingTimer) {
      clearTimeout(thumbarOptimisticPlayingTimer);
      thumbarOptimisticPlayingTimer = null;
    }
  }
  const isPlaying = thumbarOptimisticPlaying !== null ? thumbarOptimisticPlaying : livePlaying;

  const liveNcKind = snap?.ncAsm?.kind || 'off';
  if (
    thumbarOptimisticAnc !== null &&
    (liveNcKind === thumbarOptimisticAnc ||
      (thumbarOptimisticAnc === 'anc_full' && liveNcKind === 'anc_wind'))
  ) {
    thumbarOptimisticAnc = null;
    if (thumbarOptimisticAncTimer) {
      clearTimeout(thumbarOptimisticAncTimer);
      thumbarOptimisticAncTimer = null;
    }
  }
  const ncKind = thumbarOptimisticAnc !== null ? thumbarOptimisticAnc : liveNcKind;

  const liveSaverOn = snap?.batterySaver?.enabled === true;
  if (thumbarOptimisticSaver !== null && liveSaverOn === thumbarOptimisticSaver) {
    thumbarOptimisticSaver = null;
    if (thumbarOptimisticSaverTimer) {
      clearTimeout(thumbarOptimisticSaverTimer);
      thumbarOptimisticSaverTimer = null;
    }
  }
  const saverOn = thumbarOptimisticSaver !== null ? thumbarOptimisticSaver : liveSaverOn;

  const trackTitle = (snap?.playback?.trackTitle || '').trim();
  const ambLevel = snap?.ncAsm?.kind === 'ambient' ? snap.ncAsm.level : 20;
  const theme = nativeTheme.shouldUseDarkColors ? 'dark' : 'light';
  const pulse = thumbarPulseButton || '';

  const key = `${isReady}|${isPlaying}|${trackTitle}|${ncKind}|${ambLevel}|${saverOn}|${theme}|${pulse}`;
  if (!force && key === lastThumbarKey) return;

  // CRITICAL: Electron's TaskbarHost::GetThumbarButtonFlags (taskbar_host.cc) rejects
  // the string 'enabled' and returns false AFTER clearing callback_map_. Enabled buttons
  // MUST pass an empty flags array [] (which maps to THBF_ENABLED = 0).
  const mediaFlags = [];
  const deviceFlags = isReady ? [] : ['disabled'];

  const playTooltip = isPlaying
    ? trackTitle
      ? `Pause — ${trackTitle}`
      : 'Pause'
    : trackTitle
      ? `Play — ${trackTitle}`
      : 'Play';

  let ancIcon = `thumb-anc-off-${theme}.png`;
  let ancTooltip = 'Noise Control Off · Click for ANC';
  if (!isReady) {
    ancTooltip = 'Noise Control (Connect headphones)';
  } else if (ncKind === 'anc_full' || ncKind === 'anc_wind') {
    ancIcon = 'thumb-anc-full.png';
    ancTooltip =
      ncKind === 'anc_wind'
        ? 'Wind Noise Reduction · Click for Ambient Sound'
        : 'ANC Full · Click for Ambient Sound';
  } else if (ncKind === 'ambient') {
    ancIcon = 'thumb-anc-ambient.png';
    ancTooltip = `Ambient Sound (Level ${ambLevel}) · Click to turn Off`;
  }

  const saverIcon = saverOn ? 'thumb-saver-on.png' : `thumb-saver-off-${theme}.png`;
  const saverTooltip = !isReady
    ? 'Battery Saver (Connect headphones)'
    : saverOn
      ? 'Battery Saver ON · Click to restore settings'
      : 'Battery Saver OFF · Click for minimal power';

  const buttons = [
    {
      tooltip: 'Previous Track',
      icon: loadThumbarIcon(pulse === 'prev' ? 'thumb-prev-active.png' : `thumb-prev-${theme}.png`),
      flags: mediaFlags,
      click: () => {
        logShell('thumbar click: previous');
        pulseThumbarButton('prev');
        void rpcCall('sendPlaybackControl', { op: 'previous' }).catch((err) => {
          logShell(`thumbar previous error: ${err?.message || err}`);
        });
      },
    },
    {
      tooltip: playTooltip,
      icon: loadThumbarIcon(isPlaying ? `thumb-pause-${theme}.png` : `thumb-play-${theme}.png`),
      flags: mediaFlags,
      click: () => {
        const currentlyPlaying =
          thumbarOptimisticPlaying !== null
            ? thumbarOptimisticPlaying
            : latestSnapshot?.playback?.isPlaying === true;
        const op = currentlyPlaying ? 'pause' : 'play';
        logShell(`thumbar click: play-pause -> ${op}`);
        // Immediate visual feedback right on the taskbar icon before SMTC poll settles
        setOptimisticPlaying(!currentlyPlaying);
        updateThumbarButtons(latestSnapshot, true);
        void rpcCall('sendPlaybackControl', { op }).catch((err) => {
          logShell(`thumbar ${op} error: ${err?.message || err}`);
          thumbarOptimisticPlaying = null;
          updateThumbarButtons(latestSnapshot, true);
        });
      },
    },
    {
      tooltip: 'Next Track',
      icon: loadThumbarIcon(pulse === 'next' ? 'thumb-next-active.png' : `thumb-next-${theme}.png`),
      flags: mediaFlags,
      click: () => {
        logShell('thumbar click: next');
        pulseThumbarButton('next');
        void rpcCall('sendPlaybackControl', { op: 'next' }).catch((err) => {
          logShell(`thumbar next error: ${err?.message || err}`);
        });
      },
    },
    {
      tooltip: '',
      icon: loadThumbarIcon(`thumb-sep-${theme}.png`),
      flags: ['noninteractive', 'nobackground'],
      click: () => {},
    },
    {
      tooltip: ancTooltip,
      icon: loadThumbarIcon(ancIcon),
      flags: deviceFlags,
      click: () => {
        const curAnc = thumbarOptimisticAnc ?? (latestSnapshot?.ncAsm?.kind || 'off');
        const nextAnc = predictNextAncKind(curAnc);
        logShell(`thumbar click: cycleNcAsm (${curAnc} -> ${nextAnc})`);
        setOptimisticAnc(nextAnc);
        if (nextAnc !== 'off' && (thumbarOptimisticSaver ?? latestSnapshot?.batterySaver?.enabled)) {
          setOptimisticSaver(false);
        }
        updateThumbarButtons(latestSnapshot, true);
        void rpcCall('cycleNcAsm')
          .then(() => rpcCall('getSnapshot'))
          .then((s) => {
            thumbarOptimisticAnc = null;
            if (thumbarOptimisticAncTimer) {
              clearTimeout(thumbarOptimisticAncTimer);
              thumbarOptimisticAncTimer = null;
            }
            if (s) {
              latestSnapshot = s;
              updateThumbarButtons(s, true);
            }
            announceSnapshotNcAsm(s);
          })
          .catch((err) => {
            logShell(`thumbar cycleNcAsm error: ${err?.message || err}`);
            thumbarOptimisticAnc = null;
            updateThumbarButtons(latestSnapshot, true);
            emitShellAnnouncement('Setting not applied', 'error');
          });
      },
    },
    {
      tooltip: saverTooltip,
      icon: loadThumbarIcon(saverIcon),
      flags: deviceFlags,
      click: () => {
        const currentlySaver =
          thumbarOptimisticSaver !== null
            ? thumbarOptimisticSaver
            : latestSnapshot?.batterySaver?.enabled === true;
        const nextEnabled = !currentlySaver;
        logShell(`thumbar click: setBatterySaverMode -> ${nextEnabled}`);
        // Flip the leaf color immediately (<5ms) while the 6-7 Bluetooth commands apply
        setOptimisticSaver(nextEnabled);
        if (nextEnabled) {
          setOptimisticAnc('off');
        }
        updateThumbarButtons(latestSnapshot, true);
        void rpcCall('setBatterySaverMode', { enabled: nextEnabled })
          .then((s) => {
            thumbarOptimisticSaver = null;
            if (thumbarOptimisticSaverTimer) {
              clearTimeout(thumbarOptimisticSaverTimer);
              thumbarOptimisticSaverTimer = null;
            }
            thumbarOptimisticAnc = null;
            if (thumbarOptimisticAncTimer) {
              clearTimeout(thumbarOptimisticAncTimer);
              thumbarOptimisticAncTimer = null;
            }
            if (s) {
              latestSnapshot = s;
              updateThumbarButtons(s, true);
            }
            emitShellAnnouncement(
              s?.batterySaver?.enabled
                ? 'Battery saver on'
                : 'Battery saver off. Previous settings restored',
              s?.batterySaver?.enabled ? 'on' : 'disabled',
            );
          })
          .catch((err) => {
            logShell(`thumbar setBatterySaverMode error: ${err?.message || err}`);
            thumbarOptimisticSaver = null;
            thumbarOptimisticAnc = null;
            updateThumbarButtons(latestSnapshot, true);
            emitShellAnnouncement('Setting not applied', 'error');
          });
      },
    },
  ];

  try {
    const ok = mainWindow.setThumbarButtons(buttons);
    if (ok) {
      lastThumbarKey = key;
      thumbarRetryCount = 0;
      logShell(
        `thumbar updated ok=true ready=${isReady} playing=${isPlaying} anc=${ncKind} saver=${saverOn}`,
      );
    } else if (!thumbarRetryTimer && thumbarRetryCount < 5) {
      // Explorer may not have finished registering TaskbarButtonCreated yet; retry with backoff
      thumbarRetryCount += 1;
      const delayMs = 200 * thumbarRetryCount;
      logShell(`thumbar update returned false (attempt ${thumbarRetryCount}), retrying in ${delayMs}ms`);
      thumbarRetryTimer = setTimeout(() => {
        thumbarRetryTimer = null;
        updateThumbarButtons(latestSnapshot, true);
      }, delayMs);
    }
  } catch (err) {
    logShell(`thumbar exception: ${err?.message || err}`);
  }
}

function loadBootDesktopPrefsSync() {
  try {
    const p = path.join(app.getPath('userData'), 'preferences.json');
    if (!fs.existsSync(p)) return;
    const parsed = JSON.parse(fs.readFileSync(p, 'utf8'));
    if (typeof parsed?.minimizeToTrayOnClose === 'boolean') {
      minimizeToTrayOnClose = parsed.minimizeToTrayOnClose;
    }
    if (typeof parsed?.themePreference === 'string') {
      latestThemePref = parsed.themePreference;
    }
  } catch {
    // ignore malformed or first-run preferences
  }
}

function readOsLoginItemEnabled() {
  if (!app.isPackaged || (process.platform !== 'win32' && process.platform !== 'darwin')) {
    return null;
  }
  try {
    if (process.platform === 'win32') {
      const info = app.getLoginItemSettings({
        path: process.execPath,
        args: [AUTOSTART_ARG],
      });
      return Boolean(info.executableWillLaunchAtLogin ?? info.openAtLogin);
    }
    const info = app.getLoginItemSettings();
    return Boolean(info.openAtLogin);
  } catch {
    return null;
  }
}

function applyLoginItemSetting(enabled, hideInTray) {
  if (!app.isPackaged || (process.platform !== 'win32' && process.platform !== 'darwin')) {
    return;
  }
  try {
    if (process.platform === 'win32') {
      app.setLoginItemSettings({
        openAtLogin: Boolean(enabled),
        path: process.execPath,
        args: [AUTOSTART_ARG],
      });
    } else if (process.platform === 'darwin') {
      app.setLoginItemSettings({
        openAtLogin: Boolean(enabled),
        openAsHidden: Boolean(hideInTray),
      });
    }
  } catch {
    // ignore OS policy restrictions
  }
}

function applyDesktopPreferences(prefs, syncOsLoginItem = false) {
  if (!prefs || typeof prefs !== 'object') return;
  minimizeToTrayOnClose = prefs.minimizeToTrayOnClose !== false;
  latestThemePref = prefs.themePreference || 'system';
  registerGlobalHotkeys(prefs);
  applyTitleBarTheme(latestThemePref);
  if (syncOsLoginItem && typeof prefs.launchOnStartup === 'boolean') {
    applyLoginItemSetting(prefs.launchOnStartup, minimizeToTrayOnClose);
  }
}

function createMainWindow() {
  const iconPath =
    resolveIconPath(process.platform === 'win32' ? 'icon.ico' : 'icon.png') ||
    resolveIconPath('128x128.png');
  const isDark =
    latestThemePref === 'dark' || (latestThemePref !== 'light' && nativeTheme.shouldUseDarkColors);

  mainWindow = new BrowserWindow({
    title: APP_NAME,
    width: 1060,
    height: 740,
    minWidth: 840,
    minHeight: 600,
    show: false,
    autoHideMenuBar: true,
    titleBarStyle: process.platform === 'darwin' ? 'hiddenInset' : 'hidden',
    ...(process.platform === 'darwin'
      ? {
          trafficLightPosition: { x: 14, y: 11 },
        }
      : {}),
    ...(process.platform === 'win32'
      ? {
          titleBarOverlay: {
            color: '#00000000',
            symbolColor: isDark ? '#d4d8e0' : '#181b22',
            height: 36,
          },
        }
      : {}),
    backgroundColor: isDark ? '#0d0f13' : '#f2f3f6',
    icon: iconPath || undefined,
    webPreferences: {
      preload: path.join(__dirname, 'preload.cjs'),
      contextIsolation: true,
      nodeIntegration: false,
      sandbox: true,
    },
  });

  mainWindow.once('ready-to-show', () => {
    // On OS autostart, start quietly in the system tray / menu bar if background-on-close is enabled
    if (!isStartedViaAutostart() || !minimizeToTrayOnClose) {
      mainWindow.show();
      mainWindow.focus();
      updateThumbarButtons(latestSnapshot, true);
    }
  });

  // Re-attach Windows taskbar thumbnail toolbar whenever window returns from system tray
  mainWindow.on('show', () => {
    setTimeout(() => updateThumbarButtons(latestSnapshot, true), 60);
  });
  mainWindow.on('restore', () => {
    setTimeout(() => updateThumbarButtons(latestSnapshot, true), 60);
  });

  // Closing either hides to system tray / menu bar or quits completely depending on user preference
  mainWindow.on('close', (event) => {
    if (!isQuitting && minimizeToTrayOnClose) {
      event.preventDefault();
      if (process.platform === 'darwin' && mainWindow.isFullScreen()) {
        mainWindow.once('leave-full-screen', () => {
          if (mainWindow && !mainWindow.isDestroyed()) {
            mainWindow.hide();
          }
        });
        mainWindow.setFullScreen(false);
      } else {
        mainWindow.hide();
      }
    } else {
      isQuitting = true;
    }
  });

  const devUrl = process.env.VITE_DEV_SERVER_URL;
  if (devUrl) {
    void mainWindow.loadURL(devUrl);
  } else {
    const indexPath = path.join(__dirname, '..', 'dist', 'index.html');
    void mainWindow.loadFile(indexPath);
  }
}

// Single generic IPC bridge forwarding directly to pure-Rust canopy-engine
ipcMain.handle('canopy:rpc', async (_event, method, params) => {
  const res = await rpcCall(method, params);
  if (method === 'getSnapshot' && res && typeof res === 'object') {
    latestSnapshot = res;
    updateTrayState(res);
    updateThumbarButtons(res);
  } else if (method === 'getPreferences' && res && typeof res === 'object') {
    const osStartup = readOsLoginItemEnabled();
    if (osStartup !== null) {
      res.launchOnStartup = osStartup;
    }
  } else if (method === 'savePreferences' && params?.prefs) {
    applyDesktopPreferences(params.prefs, true);
  }
  return res;
});

app.whenReady().then(async () => {
  loadBootDesktopPrefsSync();
  applyTitleBarTheme(latestThemePref);
  setupMacApplicationMenu();
  startEngine();
  setupTray();
  createMainWindow();

  nativeTheme.on('updated', () => {
    applyTitleBarTheme(latestThemePref);
    updateThumbarButtons(latestSnapshot, true);
  });

  try {
    const prefs = await rpcCall('getPreferences');
    applyDesktopPreferences(prefs, false);
  } catch {
    // defaults handled by engine
  }

  app.on('activate', () => {
    showMainWindow();
  });
});

app.on('before-quit', () => {
  isQuitting = true;
  if (engineRestartTimer) {
    clearTimeout(engineRestartTimer);
    engineRestartTimer = null;
  }
  if (thumbarRetryTimer) {
    clearTimeout(thumbarRetryTimer);
    thumbarRetryTimer = null;
  }
  if (thumbarOptimisticPlayingTimer) {
    clearTimeout(thumbarOptimisticPlayingTimer);
    thumbarOptimisticPlayingTimer = null;
  }
  if (thumbarOptimisticAncTimer) {
    clearTimeout(thumbarOptimisticAncTimer);
    thumbarOptimisticAncTimer = null;
  }
  if (thumbarOptimisticSaverTimer) {
    clearTimeout(thumbarOptimisticSaverTimer);
    thumbarOptimisticSaverTimer = null;
  }
  if (thumbarPulseTimer) {
    clearTimeout(thumbarPulseTimer);
    thumbarPulseTimer = null;
  }
  globalShortcut.unregisterAll();
  if (engineProc && !engineProc.killed) {
    try {
      engineProc.stdin.end();
      engineProc.kill();
    } catch {
      // ignore
    }
  }
  if (engineLogStream) {
    try {
      engineLogStream.end();
    } catch {
      // ignore
    }
  }
});

app.on('window-all-closed', () => {
  if (!minimizeToTrayOnClose || isQuitting) {
    isQuitting = true;
    app.quit();
  }
});
