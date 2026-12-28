// Vitest for the site's TypeScript helpers (`pnpm test`). Coverage is always
// on, so `pnpm test` and CI measure the same thing; report only, never a
// threshold (docs/TESTING.md, Coverage). `include` matters: without it vitest
// counts only the files some test happened to load.
import { defineConfig } from "vitest/config";

export default defineConfig({
  test: {
    coverage: {
      enabled: true,
      provider: "v8",
      include: ["src/**/*.ts"],
      exclude: ["src/**/*.test.ts", "src/**/*.d.ts"],
      reporter: ["text-summary", "json-summary"],
    },
  },
});
