export type PhotoAngle = "side" | "front45" | "rear45" | "front" | "rear";
export type PhotoMap = Record<PhotoAngle, number | null>;
export const photoAngles: ReadonlyArray<{ id: PhotoAngle; label: string }>;
export function photoUrl(angle: PhotoAngle, version: number, key?: string): string;
export function orderedPhotoAngles(available: readonly PhotoAngle[]): PhotoAngle[];
export function angleAfterHorizontalDrag(ordered: readonly PhotoAngle[], initial: PhotoAngle, deltaX: number): PhotoAngle;
export function showPhotos(box: Element, photos: Partial<PhotoMap> | null | undefined, key?: string): boolean;
