import path from "node:path";
import { app, BrowserWindow, Menu, session } from "electron";

import { EngineEventSchema, type EngineEvent } from "../shared/contracts";
import { IPC_CHANNELS } from "../shared/ipc";
import { EngineClient } from "./engine/EngineClient";
import { registerIpcHandlers } from "./ipc";
import {
  configureSessionSecurity,
  getDevServerUrl,
  hardenWebContents,
  type RendererLocationPolicy
} from "./security";

const engine = new EngineClient();
let mainWindow: BrowserWindow | null = null;
let quitting = false;
let activePolicy: RendererLocationPolicy | null = null;

const gotSingleInstanceLock = app.requestSingleInstanceLock();
if (!gotSingleInstanceLock) {
  app.quit();
} else {
  app.enableSandbox();

  app.on("second-instance", () => {
    if (!mainWindow) return;
    if (mainWindow.isMinimized()) mainWindow.restore();
    mainWindow.show();
    mainWindow.focus();
  });

  app.on("web-contents-created", (_event, contents) => {
    contents.on("will-attach-webview", (event) => {
      event.preventDefault();
    });
  });

  app.on("window-all-closed", () => {
    if (process.platform !== "darwin") app.quit();
  });

  app.on("activate", () => {
    if (BrowserWindow.getAllWindows().length === 0 && activePolicy) createWindow(activePolicy);
  });

  app.on("before-quit", (event) => {
    if (quitting) return;
    quitting = true;
    event.preventDefault();
    void engine.stop().finally(() => app.quit());
  });

  void app.whenReady().then(() => {
    Menu.setApplicationMenu(null);

    const devServerUrl = getDevServerUrl();
    const distDir = path.resolve(__dirname, "../../dist");
    const policy: RendererLocationPolicy = { devServerUrl, distDir };
    activePolicy = policy;

    configureSessionSecurity(session.defaultSession, policy);
    registerIpcHandlers(engine, () => mainWindow, policy);

    const forwardEvent = (event: EngineEvent) => {
      const parsed = EngineEventSchema.safeParse(event);
      if (!parsed.success) return;
      if (!mainWindow || mainWindow.isDestroyed()) return;
      if (mainWindow.webContents.isDestroyed()) return;
      mainWindow.webContents.send(IPC_CHANNELS.engineEvent, parsed.data);
    };

    engine.on("event", forwardEvent);
    engine.on("status", (status) => {
      forwardEvent({ type: "engine.status", requestId: null, payload: status });
    });

    createWindow(policy);
    void engine.start();
  });
}

function createWindow(policy: RendererLocationPolicy): void {
  const window = new BrowserWindow({
    width: 1440,
    height: 920,
    minWidth: 1080,
    minHeight: 700,
    show: false,
    backgroundColor: "#070b12",
    title: "RecoverX",
    autoHideMenuBar: true,
    webPreferences: {
      preload: path.join(__dirname, "preload.js"),
      contextIsolation: true,
      nodeIntegration: false,
      nodeIntegrationInWorker: false,
      nodeIntegrationInSubFrames: false,
      sandbox: true,
      webSecurity: true,
      allowRunningInsecureContent: false,
      experimentalFeatures: false,
      webviewTag: false,
      navigateOnDragDrop: false,
      spellcheck: false,
      devTools: !app.isPackaged || process.env.RECOVERX_ENABLE_DEVTOOLS === "1"
    }
  });
  mainWindow = window;

  hardenWebContents(window.webContents);

  window.once("ready-to-show", () => {
    window.show();
  });
  window.on("closed", () => {
    if (mainWindow === window) mainWindow = null;
  });

  window.webContents.on("will-navigate", (event) => {
    event.preventDefault();
  });

  if (policy.devServerUrl) {
    void window.loadURL(policy.devServerUrl);
  } else {
    void window.loadFile(path.join(policy.distDir, "index.html"));
  }
}
