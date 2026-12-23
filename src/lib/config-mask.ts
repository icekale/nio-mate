/** `/api/config` 返回敏感字段时使用的占位值；前端把它视为“已保存，未修改” */
export const MASKED_CONFIG_VALUE = "••••••••";

export function isMaskedConfigValue(value: string | null | undefined): boolean {
  return value === MASKED_CONFIG_VALUE;
}

const MASKED_KEY_SUFFIX = /_(TOKEN|URL|KEY|CODE|BODY|MOBILEINFO|WEBHOOK|BLACKBOX)$/;

/** 复制并遮蔽看起来像凭据的字段；空值保持为空，避免前端误判“已配置” */
export function maskConfigSections<T extends Record<string, Record<string, string>>>(
  sections: T,
): T {
  const out = {} as Record<string, Record<string, string>>;
  for (const [sectionName, section] of Object.entries(sections)) {
    const masked: Record<string, string> = { ...section };
    for (const key of Object.keys(masked)) {
      if (masked[key] && MASKED_KEY_SUFFIX.test(key)) masked[key] = MASKED_CONFIG_VALUE;
    }
    out[sectionName] = masked;
  }
  return out as T;
}
