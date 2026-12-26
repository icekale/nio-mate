import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

/** desktop 内置静态服务不送 CORS 头，去掉 crossorigin 避免模块脚本加载失败 */
function stripCrossOrigin() {
  return {
    name: "strip-crossorigin",
    transformIndexHtml(html: string) {
      return html.replace(/ crossorigin/g, "");
    },
  };
}

// 开发时把接口转发给本机运行的 nio-mated（见 README「本地前端开发」）
const backend = process.env.NIO_DEV_BACKEND ?? "http://localhost:17861";
const proxy = {
  target: backend,
  changeOrigin: true,
  // 桌面页面不带车辆标识；后端还会核对来源，开发服务器的地址与它不同
  headers: { origin: backend, "x-desktop": "1" },
};

export default defineConfig({
  plugins: [react(), stripCrossOrigin()],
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
