import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// Standalone Decoupled Frontend Build Configuration
// Builds independently into ./dist and communicates with OmniRattle Headless Agent API over CORS.
export default defineConfig({
  plugins: [react()],
  base: "/",
  build: {
    outDir: "dist",
    emptyOutDir: true,
  },
  server: {
    host: "0.0.0.0",
    port: 5173,
    allowedHosts: true,
  },
  preview: {
    host: "0.0.0.0",
    port: 4173,
    allowedHosts: true,
  },
});
