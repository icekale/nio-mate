export class ApiError extends Error {
  status: number;
  constructor(status: number, message: string);
}

export function apiErrorMessage(status: number, serverMessage?: string): string;
export function extractServerMessage(data: unknown): string;

export interface ApiFetchResponse {
  ok: boolean;
  status: number;
  json(): Promise<unknown>;
}

export type ApiFetch = (path: string, init?: RequestInit) => Promise<ApiFetchResponse>;

export function createApi(options?: {
  vehicleKey?: string | null;
  fetchImpl?: ApiFetch;
}): (path: string, init?: RequestInit) => Promise<Record<string, any>>;

export function appendChildren(node: any, children: any): any;
export function make(tag: string, props?: Record<string, any>, ...children: any[]): any;
export function pageHeader(
  title: string,
  subtitle?: string,
  options?: { onRefresh?: (() => void) | null; actions?: any[]; headingTag?: string },
): any;

export function navigateTarget(target: string, win?: any): "parent" | "self";

export interface LinkCardSpec {
  title: string;
  message?: string;
  links?: Array<[string, string, boolean?]>;
}

export function linkCardForRoute(route: string): LinkCardSpec;
export function renderLinkCard(spec: LinkCardSpec): any;
export function renderDetailsPage(ctx: any): void;
export function renderLegacyFallback(ctx: any, route: string): void;

export function resolveRoute(rawHash?: string | null): { route: string; source: string };
export function toCsv(rows: Array<Array<string | number | null | undefined>>): string;
