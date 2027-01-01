import { defineConfig } from "vite";

// `npm run dev` runs these pages from their source, with the ballot box of another server:
// BALLOT=https://the-ballot-site npm run dev
const proxy = { "/api": { target: process.env.BALLOT ?? "http://127.0.0.1:8080", changeOrigin: true } };

export default defineConfig({
  build: { rollupOptions: { input: ["index.html", "ballot/index.html"] } },
  server: { proxy },
});
