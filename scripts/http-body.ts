import type http from "node:http";

export class BodyTooLarge extends Error {
  constructor(readonly limit: number) {
    super(`请求体超过 ${limit} 字节`);
    this.name = "BodyTooLarge";
  }
}

/**
 * 读取 JSON 类请求体，并在超过上限时立即停止累积。
 *
 * 先看 Content-Length 可以省掉整段读取；没有该头时按实际字节数判断。
 * 超限后不再监听 data，避免连接继续把数据灌进内存。
 */
export function readBodyLimited(req: http.IncomingMessage, limit: number): Promise<string> {
  return new Promise((resolve, reject) => {
    const declared = Number(req.headers["content-length"]);
    if (Number.isFinite(declared) && declared > limit) {
      req.resume();
      reject(new BodyTooLarge(limit));
      return;
    }

    const chunks: Buffer[] = [];
    let size = 0;
    let settled = false;

    req.on("data", (chunk: Buffer) => {
      if (settled) return;
      size += chunk.length;
      if (size > limit) {
        settled = true;
        chunks.length = 0;
        req.resume();
        reject(new BodyTooLarge(limit));
        return;
      }
      chunks.push(chunk);
    });
    req.on("end", () => {
      if (!settled) resolve(Buffer.concat(chunks).toString("utf8"));
    });
    req.on("error", (error) => {
      if (!settled) reject(error);
    });
  });
}

export function isBodyTooLarge(error: unknown): error is BodyTooLarge {
  return error instanceof BodyTooLarge;
}
