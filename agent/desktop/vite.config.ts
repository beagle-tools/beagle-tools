/// <reference types="vitest/config" />
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

// 1421, not Tauri's default 1420: the Tandem dev server already owns that
// port, and both apps are often open at once.
export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: {
    port: 1421,
    strictPort: true,
    watch: { ignored: ["**/src-tauri/**"] },
  },
  // Unit tests live beside the code; e2e/ is Playwright's and
  // ../scripts/*.test.mjs run under node:test (both via package.json).
  test: {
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
