import { useState } from "react";

/** Keep the draft intact while typing: `0.` is not yet a finished number. */
export function ConfidenceInput({ value, onChange, label }: { value: number; onChange: (value: number) => void; label: string }) {
  const [draft, setDraft] = useState<string | null>(null);
  const parse = (text: string) => {
    const normalized = text.trim().replace(",", ".");
    if (!/^(?:\d+(?:\.\d*)?|\.\d+)$/.test(normalized)) return null;
    const number = Number(normalized);
    return number >= 0 && number <= 1 ? number : null;
  };
  return <input type="text" inputMode="decimal" role="spinbutton" aria-label={label}
    aria-valuemin={0} aria-valuemax={1} aria-valuenow={value}
    value={draft ?? value.toFixed(2)}
    onChange={event => {
      const text = event.currentTarget.value;
      setDraft(text);
      const number = parse(text);
      if (number !== null) onChange(number);
    }}
    onBlur={() => setDraft(null)}
    onKeyDown={event => {
      if (event.key === "ArrowUp" || event.key === "ArrowDown") {
        event.preventDefault();
        event.stopPropagation();
        onChange(Math.max(0, Math.min(1, Math.round((value + (event.key === "ArrowUp" ? 0.05 : -0.05)) * 100) / 100)));
        setDraft(null);
      } else if (event.key === "Enter" || event.key === "Escape") {
        event.preventDefault();
        setDraft(null);
      }
    }} />;
}
