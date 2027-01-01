export const PACKAGES: string[];
/** 返回最新的标签。read 取一个地址的内容，测试时换掉 */
export function mirror(site: string, read?: (url: string) => Promise<Buffer>): Promise<string>;
