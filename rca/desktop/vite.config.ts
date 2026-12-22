/// <reference types="vitest/config" />
import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

const host = process.env.TAURI_DEV_HOST;

// https://vitejs.dev/config/
export default defineConfig({
  plugins: [react()],

  // Vite options tailored for Tauri development.
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: host ?? false,
    hmr: host ? { protocol: "ws", host, port: 1421 } : undefined,
    watch: {
      // The Rust side is watched by cargo, not vite.
      ignored: ["**/src-tauri/**"],
    },
  },

  test: {
    environment: "jsdom",
    // e2e/*.spec.ts are Playwright's (`pnpm e2e`), not vitest's.
    include: ["src/**/*.test.{ts,tsx}"],
    coverage: {
      // Always on, so `pnpm test` and CI measure the same thing; report only,
      // never a threshold (docs/TESTING.md, Coverage). `include` matters:
      // without it vitest counts only the files some test happened to load.
      enabled: true,
      provider: "v8",
      include: ["src/**/*.{ts,tsx}"],
      // Test-only code: unit tests, type declarations, Playwright's IPC
      // mocks (src/e2e) and shared test fixtures (src/test).
      exclude: ["src/**/*.test.{ts,tsx}", "src/**/*.d.ts", "src/e2e/**", "src/test/**"],
      reporter: ["text-summary", "json-summary"],
    },
  },
});
