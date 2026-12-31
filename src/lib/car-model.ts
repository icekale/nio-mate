import { localFetch, workspaceKey } from "./local-api";
import type { NioCar } from "./nio-account";

type ShownCar = Pick<NioCar, "name" | "model" | "image">;

/** 车型代号，如 ES9、ET5T、L90、Firefly；没有单独的车型时从名称里找 */
export function modelCode(car?: { model?: string; name?: string }): string | undefined {
  return [car?.model, car?.name].map(label => {
    const text = label?.toUpperCase().replace(/\s/g, "").replace("TOURING", "T") ?? "";
    return text.match(/E[SCT]\dT?|L[689]0/)?.[0] ?? (/FIREFLY|萤火虫/.test(text) ? "Firefly" : undefined);
  }).find(Boolean);
}

/** 当前车辆的名字、车型和实车图；读不到时为 undefined */
export async function fetchCurrentCar(): Promise<ShownCar | undefined> {
  try {
    const { session } = await (await localFetch("/api/session")).json() as { session?: { vehicles?: Array<ShownCar & { key: string; selected?: boolean }> } };
    return session?.vehicles?.find(car => workspaceKey ? car.key === workspaceKey : car.selected);
  } catch {
    return undefined;
  }
}

/** 当前车辆的车型；读不到时为 undefined */
export const fetchModelCode = async () => modelCode(await fetchCurrentCar());
