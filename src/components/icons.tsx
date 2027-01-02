/** 卡片和按钮上的小图标：画在 24 格里，线条跟着文字的颜色 */
import type { ReactNode } from "react";

const drawn = (lines: string, more?: ReactNode, size = 18, width = 1.8) => () =>
  <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth={width}
    strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d={lines} />{more}</svg>;

export const IconBattery = drawn("M22 10.5v3M6 10v4M9.5 10v4", <rect x="2" y="7" width="17" height="10" rx="2.5" />);
/** 车门，上半截是窗 */
export const IconDoor = drawn("M4 19.5V11l5-6.5h9a2 2 0 0 1 2 2v13zM4 11.5h16M15 15h2.5");
export const IconWindow = drawn("M2.5 17.5 7.7 7.6a2 2 0 0 1 1.8-1.1H19a2 2 0 0 1 2 2v9zM12.5 6.5v11");
export const IconTyre = drawn("M12 3.5V8M12 16v4.5M3.5 12H8M16 12h4.5", <><circle cx="12" cy="12" r="8.5" /><circle cx="12" cy="12" r="4" /></>);
/** 近光灯 */
export const IconLight = drawn("M13 6v12c4.6 0 7.5-2.6 7.5-6S17.6 6 13 6zM9.5 7.5l-6 1.5M9.5 12h-6M9.5 16.5l-6-1.5");
export const IconTemp = drawn("M14.5 13.6V5.5a2.5 2.5 0 0 0-5 0v8.1a4.5 4.5 0 1 0 5 0zM12 9.5v8");
/** 几个可以推动的开关 */
export const IconModes = drawn("M5 4v6.5M5 15.5V20M12 4v2.5M12 11.5V20M19 4v8.5M19 17.5V20",
  <><circle cx="5" cy="13" r="2.5" /><circle cx="12" cy="9" r="2.5" /><circle cx="19" cy="15" r="2.5" /></>);
export const IconSeat = drawn("M8 3.5h2.2L12 13.5h5a2 2 0 0 1 2 2V17H9.6a2 2 0 0 1-2-1.7L6 5.8a2 2 0 0 1 2-2.3zM10 17v3.5M17 17v3.5");
/** 车钥匙 */
export const IconKey = drawn("M10 8V5.5a2 2 0 0 1 4 0V8M10.2 12.5h3.6M12 17v.01", <rect x="7" y="8" width="10" height="13" rx="4" />);
export const IconWifi = drawn("M3.5 9.5a12.5 12.5 0 0 1 17 0M6.8 13.2a7.7 7.7 0 0 1 10.4 0M10 16.6a3 3 0 0 1 4 0M12 19.8v.01");
export const IconWrench = drawn("M19.7 7.6a5 5 0 0 1-6.6 6.1l-5.9 5.9a2 2 0 0 1-2.8-2.8l5.9-5.9a5 5 0 0 1 6.1-6.6L13.5 7.2l.6 2.7 2.7.6z");
/** 纸箱 */
export const IconCube = drawn("M4 9l2.5-4.5h11L20 9M10 13h4", <rect x="4" y="9" width="16" height="11" rx="1.5" />);
export const IconGps = drawn("M12 21.5c4-4.3 6.5-7.8 6.5-11.2a6.5 6.5 0 0 0-13 0c0 3.4 2.5 6.9 6.5 11.2z", <circle cx="12" cy="10.2" r="2.3" />);
export const IconPlug = drawn("M8.5 3v5M15.5 3v5M6 8h12v3a6 6 0 0 1-12 0zM12 17v4");
export const IconCar = drawn("M5 11.5l1.6-4.6a2 2 0 0 1 1.9-1.4h7a2 2 0 0 1 1.9 1.4l1.6 4.6M4 17.5v-4a2 2 0 0 1 2-2h12a2 2 0 0 1 2 2v4zM6 17.5v2M18 17.5v2M7.5 14.5h1M15.5 14.5h1");
/** 一来一回，换电 */
export const IconSwap = drawn("M4 8.5h15L15.5 5M20 15.5H5L8.5 19");
export const IconLock = drawn("M8 10.5V7a4 4 0 0 1 8 0v3.5", <rect x="4.5" y="10.5" width="15" height="10" rx="2.5" />, 12, 2);

/* 卡片右上角的按钮 */
export const IconJson = drawn("M9 4H7.5A2.5 2.5 0 0 0 5 6.5V10l-2 2 2 2v3.5A2.5 2.5 0 0 0 7.5 20H9M15 4h1.5A2.5 2.5 0 0 1 19 6.5V10l2 2-2 2v3.5a2.5 2.5 0 0 1-2.5 2.5H15", undefined, 14);
export const IconEyeOff = drawn("M4 4l16 16M9.5 5.6a9.6 9.6 0 0 1 2.5-.3c5 0 8.2 4 9.3 6.7a12 12 0 0 1-2.6 3.7M6.2 7.6A12.6 12.6 0 0 0 2.7 12c1.1 2.7 4.3 6.7 9.3 6.7 1.5 0 2.9-.4 4.1-.9M9.9 10a2.9 2.9 0 0 0 4.1 4.1", undefined, 14);
/** 六个点，按住可以拖动 */
export const IconGrip = drawn("M9 6v.01M15 6v.01M9 12v.01M15 12v.01M9 18v.01M15 18v.01", undefined, 14, 3);

/* 紧凑视图最上面的按钮 */
export const IconLog = drawn("M5 5h14M5 10h14M5 15h9M5 20h6", undefined, 24);
export const IconSliders = drawn("M4 8h8M17 8h3M4 16h3M12 16h8", <><circle cx="14.5" cy="8" r="2.5" /><circle cx="9.5" cy="16" r="2.5" /></>, 24);
export const IconAccount = drawn("M4.5 20.5c.6-4 3.6-6 7.5-6s6.9 2 7.5 6", <circle cx="12" cy="8" r="4" />, 24);
