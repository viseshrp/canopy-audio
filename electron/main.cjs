const { app, BrowserWindow, ipcMain, Menu, Tray, globalShortcut, nativeImage, nativeTheme } = require('electron');
const path = require('node:path');
const fs = require('node:fs');
const { spawn } = require('node:child_process');
const readline = require('node:readline');

const APP_NAME = 'Canopy Audio';
let mainWindow = null;
let tray = null;
let engineProc = null;
let engineLogStream = null;
let engineRestartTimestamps = [];
let engineRestartTimer = null;
let isQuitting = false;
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

function setupTray() {
  const iconPath = resolveIconPath('tray.png') || resolveIconPath('32x32.png');
  const icon = iconPath ? nativeImage.createFromPath(iconPath) : nativeImage.createEmpty();
  tray = new Tray(icon);
  tray.setToolTip(APP_NAME);
  tray.setContextMenu(buildTrayMenu(latestSnapshot));
  tray.on('click', () => {
    if (mainWindow && mainWindow.isVisible() && mainWindow.isFocused()) {
      mainWindow.hide();
    } else {
      showMainWindow();
    }
  });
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
  if (!mainWindow || mainWindow.isDestroyed() || process.platform !== 'win32') return;
  const isDark =
    themePref === 'dark' || (themePref !== 'light' && nativeTheme.shouldUseDarkColors);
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

function createMainWindow() {
  const iconPath =
    resolveIconPath(process.platform === 'win32' ? 'icon.ico' : 'icon.png') ||
    resolveIconPath('128x128.png');
  const isDark = nativeTheme.shouldUseDarkColors;

  mainWindow = new BrowserWindow({
    title: APP_NAME,
    width: 1060,
    height: 740,
    minWidth: 840,
    minHeight: 600,
    show: false,
    autoHideMenuBar: true,
    titleBarStyle: process.platform === 'darwin' ? 'hiddenInset' : 'hidden',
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
    mainWindow.show();
    mainWindow.focus();
  });

  // Closing the window hides cleanly to system tray (Quit from tray exits fully)
  mainWindow.on('close', (event) => {
    if (!isQuitting) {
      event.preventDefault();
      mainWindow.hide();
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
  if (method === 'savePreferences' && params?.prefs) {
    registerGlobalHotkeys(params.prefs);
    applyTitleBarTheme(params.prefs.themePreference);
  }
  return res;
});

app.whenReady().then(async () => {
  startEngine();
  setupTray();
  createMainWindow();

  try {
    const prefs = await rpcCall('getPreferences');
    registerGlobalHotkeys(prefs);
    applyTitleBarTheme(prefs?.themePreference);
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
  // Stay resident in system tray until user clicks Quit
});
