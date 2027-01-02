import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "../apps/web/access.js";
import "../apps/web/skin.js";
import { ErrorBoundary } from "./components/ErrorBoundary";
import { part } from "./lib/part";
import "../apps/web/tokens.css";
import "./styles.css";
import "../apps/web/skins.css";

// 有 Mac 外壳时是应用，没有时是开发用的页面
const desktop = !!window.nioAccount;
if (desktop) document.documentElement.classList.add("desktop");
// 分成两个函数写：写在一个三元式里，打包时会合成一次调用，只剩其中一页的样式
const pages = { app: () => import("./Desktop"), dev: () => import("./App") };
const Page = part(async () => (await pages[desktop ? "app" : "dev"]()).default);
const root = createRoot(document.getElementById("root")!);
Page.ready().then(
  () => root.render(<StrictMode><ErrorBoundary><Page /></ErrorBoundary></StrictMode>),
  (error: Error) => root.render(<p className="problem" role="alert">{error.message}</p>),
);
