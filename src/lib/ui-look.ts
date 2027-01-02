/** 车况卡片的三种样子。记在这台设备上，同一页的其他部分和内嵌页面靠事件跟着变 */
export type UiLook = "classic" | "new" | "adjust";

const SAVED = "nio_ui_look";

export function readUiLook(): UiLook {
  let saved: string | null = null;
  try { saved = localStorage.getItem(SAVED); } catch { /* 读不到时用默认的 */ }
  return saved === "classic" || saved === "adjust" ? saved : "new";
}

export function applyUiLook(look: UiLook): void {
  for (const other of ["classic", "adjust"]) document.documentElement.classList.toggle(`look-${other}`, other === look);
  try { localStorage.setItem(SAVED, look); } catch { /* 这次打开仍然生效 */ }
  window.dispatchEvent(new CustomEvent<UiLook>("nio-ui-look", { detail: look }));
}
