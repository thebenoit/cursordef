import { defineConfig } from "vitest/config";

// Unit tests cover the pure TypeScript modules only: no DOM environment is needed.
export default defineConfig({
  test: {
    environment: "node",
    include: ["src/**/*.test.ts"],
  },
});
