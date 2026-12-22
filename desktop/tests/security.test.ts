import path from "node:path";
import { pathToFileURL } from "node:url";
import { describe, expect, it } from "vitest";

import { buildContentSecurityPolicy, getDevServerUrl, isAllowedRendererUrl } from "../electron/security";

describe("electron security policies", () => {
  it("builds a strict production CSP", () => {
    const csp = buildContentSecurityPolicy(null);
    expect(csp).toContain("default-src 'self'");
    expect(csp).toContain("object-src 'none'");
    expect(csp).toContain("frame-ancestors 'none'");
    expect(csp).toContain("script-src 'self'");
    expect(csp).not.toContain("unsafe-eval");
    expect(csp).not.toContain("http://");
  });

  it("adds only the local Vite origin in development", () => {
    const csp = buildContentSecurityPolicy("http://127.0.0.1:5173");
    expect(csp).toContain("connect-src 'self' http://127.0.0.1:5173 ws://127.0.0.1:5173");
    expect(csp).toContain("script-src 'self' 'unsafe-inline' http://127.0.0.1:5173");
    expect(buildContentSecurityPolicy(null)).toContain("script-src 'self'");
    expect(buildContentSecurityPolicy(null)).not.toContain("script-src 'self' 'unsafe-inline'");
  });

  it("rejects non-local dev server URLs", () => {
    const original = process.env.VITE_DEV_SERVER_URL;
    try {
      process.env.VITE_DEV_SERVER_URL = "https://evil.example";
      expect(getDevServerUrl()).toBeNull();
      process.env.VITE_DEV_SERVER_URL = "javascript:alert(1)";
      expect(getDevServerUrl()).toBeNull();
      process.env.VITE_DEV_SERVER_URL = "http://127.0.0.1:5173/";
      expect(getDevServerUrl()).toBe("http://127.0.0.1:5173");
    } finally {
      if (original === undefined) delete process.env.VITE_DEV_SERVER_URL;
      else process.env.VITE_DEV_SERVER_URL = original;
    }
  });

  it("allows renderer files only inside the built dist directory", () => {
    const distDir = path.resolve("/opt/recoverx/resources/app/dist");
    const policy = { devServerUrl: null, distDir };
    expect(isAllowedRendererUrl(pathToFileURL(path.join(distDir, "index.html")).href, policy)).toBe(true);
    expect(isAllowedRendererUrl(pathToFileURL(path.join(distDir, "..", "secret.txt")).href, policy)).toBe(false);
    expect(isAllowedRendererUrl("https://example.com", policy)).toBe(false);
    expect(isAllowedRendererUrl("file:///etc/passwd", policy)).toBe(false);
    expect(isAllowedRendererUrl("not a url", policy)).toBe(false);
  });

  it("allows the dev server origin only when configured", () => {
    const policy = {
      devServerUrl: "http://127.0.0.1:5173",
      distDir: path.resolve("/opt/recoverx/resources/app/dist")
    };
    expect(isAllowedRendererUrl("http://127.0.0.1:5173/", policy)).toBe(true);
    expect(isAllowedRendererUrl("http://127.0.0.1:5173.evil.example/", policy)).toBe(false);
    expect(isAllowedRendererUrl("http://127.0.0.1:5174/", policy)).toBe(false);
  });
});
