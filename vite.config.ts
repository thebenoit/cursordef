import { resolve } from "node:path";
import { defineConfig } from "vite";

// @ts-expect-error process is a nodejs global
const host = process.env.TAURI_DEV_HOST;

// One HTML entry per Tauri window: the bubble and the onboarding screen.
export default defineConfig(async () => ({
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host ? { protocol: "ws", host, port: 1421 } : undefined,
    watch: { ignored: ["**/src-tauri/**"] },
  },
  build: {
    // The CSP (default-src 'self') blocks data: URLs: emit every asset as a file, never inline it.
    assetsInlineLimit: 0,
    rollupOptions: {
      input: {
        popup: resolve(__dirname, "src/popup/index.html"),
        onboarding: resolve(__dirname, "src/onboarding/index.html"),
      },
    },
  },
}));
