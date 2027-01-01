import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import { accountBridge } from "./scripts/account-bridge.mjs";
import { gesturePreview } from "./scripts/gesture-preview.mjs";

export default defineConfig({
  plugins: [react(), gesturePreview(), accountBridge()],
  // 预览工具可能通过 PORT 指定端口；默认 5178。
  server: { host: "127.0.0.1", strictPort: true, port: Number(process.env.PORT) || 5178 },
});
