import path from "node:path";
import { fileURLToPath } from "node:url";
import type { Session, WebContents } from "electron";

const LOCAL_HOSTS = new Set(["127.0.0.1", "localhost", "::1"]);

export function getDevServerUrl(): string | null {
  const raw = process.env.VITE_DEV_SERVER_URL;
  if (!raw) return null;
  try {
    const url = new URL(raw);
    if (url.protocol !== "http:" || !LOCAL_HOSTS.has(url.hostname)) return null;
    return `${url.origin}${url.pathname === "/" ? "" : url.pathname}`;
  } catch {
    return null;
  }
}

export function buildContentSecurityPolicy(devServerUrl: string | null): string {
  const directives = [
    "default-src 'self'",
    "object-src 'none'",
    "base-uri 'self'",
    "form-action 'none'",
    "frame-ancestors 'none'",
    "img-src 'self' data:",
    "media-src 'self' data:",
    "font-src 'self' data:",
    "style-src 'self' 'unsafe-inline'",
    "script-src 'self'",
    "connect-src 'self'"
  ];
  if (devServerUrl) {
    const url = new URL(devServerUrl);
    const origin = url.origin;
    const wsOrigin = `ws://${url.host}`;
    // Vite's React refresh preamble is an inline module in development; the
    // relaxation is limited to the loopback dev server and never shipped.
    directives[diffIndex(directives, "script-src")] = `script-src 'self' 'unsafe-inline' ${origin}`;
    directives[diffIndex(directives, "connect-src")] = `connect-src 'self' ${origin} ${wsOrigin}`;
  }
  return directives.join("; ");
}

function diffIndex(directives: string[], prefix: string): number {
  return directives.findIndex((directive) => directive.startsWith(prefix));
}

export interface RendererLocationPolicy {
  devServerUrl: string | null;
  distDir: string;
}

export function isAllowedRendererUrl(rawUrl: string, policy: RendererLocationPolicy): boolean {
  try {
    const url = new URL(rawUrl);
    if (policy.devServerUrl) {
      const dev = new URL(policy.devServerUrl);
      if (url.protocol === "http:" && url.origin === dev.origin) return true;
    }
    if (url.protocol === "file:") {
      const filePath = path.resolve(fileURLToPath(url));
      const distDir = path.resolve(policy.distDir);
      return filePath === distDir || filePath.startsWith(distDir + path.sep);
    }
    return false;
  } catch {
    return false;
  }
}

export function configureSessionSecurity(session: Session, policy: RendererLocationPolicy): void {
  session.setPermissionRequestHandler((_webContents, _permission, callback) => {
    callback(false);
  });
  session.setPermissionCheckHandler(() => false);

  const csp = buildContentSecurityPolicy(policy.devServerUrl);
  session.webRequest.onHeadersReceived((details, callback) => {
    callback({
      responseHeaders: {
        ...details.responseHeaders,
        "Content-Security-Policy": [csp]
      }
    });
  });
}

export function hardenWebContents(contents: WebContents): void {
  contents.setWindowOpenHandler(() => ({ action: "deny" }));
  contents.on("will-navigate", (event) => {
    // The renderer is a single-page application; every navigation attempt is
    // rejected so an injected link or redirect can never escape the app shell.
    event.preventDefault();
  });
  contents.on("will-attach-webview", (event) => {
    event.preventDefault();
  });
}
