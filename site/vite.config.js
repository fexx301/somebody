import { defineConfig } from "vite";

export default defineConfig({
  build: { rollupOptions: { input: ["index.html", "ballot/index.html"] } },
  // `npm run dev` beside `somebody rehearse`
  server: { proxy: { "/api": "http://127.0.0.1:8080" } },
});
