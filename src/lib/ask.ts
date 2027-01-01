/** 做删除、退出这类事之前问一次。不能用 confirm()：Mac 应用不显示它，直接当作取消。 */
import { t } from "../../apps/web/i18n.js";
export function ask(question: string, action: string): Promise<boolean> {
  const dialog = document.createElement("dialog");
  dialog.className = "ask-first";
  const text = document.createElement("p");
  text.id = "ask-first-text";
  text.textContent = question;
  dialog.setAttribute("aria-labelledby", text.id);
  const form = document.createElement("form");
  form.method = "dialog";
  const button = (label: string, value: string, look: string) => {
    const item = document.createElement("button");
    item.className = "btn " + look;
    item.value = value;
    item.textContent = label;
    return item;
  };
  form.append(button(t`取消`, "", "ghost"), button(action, "yes", "primary"));
  dialog.append(text, form);
  (document.querySelector(".workspace") ?? document.body).append(dialog);
  dialog.showModal();
  return new Promise(resolve => dialog.addEventListener("close", () => {
    dialog.remove();
    resolve(dialog.returnValue === "yes");
  }));
}
