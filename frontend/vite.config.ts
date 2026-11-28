import { defineConfig } from "vite";
import vue from "@vitejs/plugin-vue";

const backendTarget = process.env.VITE_BACKEND_URL ?? "http://127.0.0.1:3000";

export default defineConfig({
  plugins: [vue()],
  server: {
    host: "127.0.0.1",
    port: Number(process.env.VITE_PORT ?? 5173),
    strictPort: true,
    proxy: {
      "/api": {
        target: backendTarget,
        changeOrigin: true,
      },
      "/__e2e": {
        target: backendTarget,
        changeOrigin: true,
      },
    },
  },
});
