import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// 开发时把接口转发给本机运行的 nio-mated（见 README「本地前端开发」）
const backend = process.env.NIO_DEV_BACKEND ?? "http://localhost:17861";
const proxy = {
  target: backend,
  changeOrigin: true,
  // 桌面页面不带车辆标识；后端还会核对来源，开发服务器的地址与它不同
  headers: { origin: backend, "x-desktop": "1" },
};

export default defineConfig({
  plugins: [react(), {
    // Mac 应用的页面由本机服务提供，没有 CORS 头，带着 crossorigin 的脚本会加载不了
    name: "same-origin-assets",
    transformIndexHtml: page => page.replaceAll(" crossorigin", ""),
  }],
  build: {
    modulePreload: false,
    assetsInlineLimit: 1024,
    rollupOptions: {
      input: {
        main: "index.html",
        tray: "tray.html",
      },
    },
  },
  server: {
    port: 5173,
    proxy: { "/api": proxy, "/data": proxy },
  },
});
