import type { EnvFieldDef } from "../lib/env-config";

/** 一组设置的输入框，只管显示和填写，由外面保存 */
export function EnvConfigForm({ fields, values, disabled, onChange }: {
  fields: EnvFieldDef[];
  values: Record<string, string>;
  disabled?: boolean;
  onChange: (key: string, value: string) => void;
}) {
  return <div className="env-form-grid">
    {fields.map(({ key, label, hint, type = "text" }) => {
      const Box = type === "textarea" ? "textarea" : "input";
      return <label key={key} className={hint || type === "textarea" ? "env-field-span2" : undefined}>
        {label}
        {hint && <span className="env-field-hint">{hint}</span>}
        <Box {...(type === "textarea" ? { rows: 2 } : { type })} value={values[key] ?? ""} disabled={disabled} onChange={event => onChange(key, event.target.value)} />
      </label>;
    })}
  </div>;
}
