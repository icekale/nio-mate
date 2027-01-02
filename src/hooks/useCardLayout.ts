import { useEffect, useState } from "react";
import { CARD_LAYOUT_EVENT, loadCardLayout, saveCardLayout, type CardLayoutState, type CardSection } from "../lib/card-layout";

/** 一组卡片的顺序和收起了哪几张。在别处改了，或从服务器读到后，这里跟着变 */
export function useCardLayout(section: CardSection) {
  const [layout, setLayout] = useState(() => loadCardLayout(section));
  useEffect(() => {
    const read = () => setLayout(loadCardLayout(section));
    window.addEventListener(CARD_LAYOUT_EVENT, read);
    return () => window.removeEventListener(CARD_LAYOUT_EVENT, read);
  }, [section]);
  return [layout, (next: CardLayoutState) => void saveCardLayout(section, next)] as const;
}
