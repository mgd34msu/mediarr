import { useState } from "react";
import { TextField, type TextFieldProps } from "@/ui/form";

export type NumberFieldProps = Omit<TextFieldProps, "type" | "value" | "onChange" | "onBlur"> & {
  value: number;
  onChange: (value: number) => void;
  /** What an empty box stands for. */
  empty: number;
};

/**
 * A box for a number that is always given. While it is typed in it shows what was typed, so
 * that it can be emptied and written anew; on leaving it, it shows the number that is held.
 */
export function NumberField({ value, onChange, empty, ...rest }: NumberFieldProps) {
  const [typed, setTyped] = useState<string | null>(null);
  return (
    <TextField
      {...rest}
      type="number"
      value={typed ?? String(value)}
      onChange={(event) => {
        const text = event.target.value;
        setTyped(text);
        onChange(text === "" ? empty : Number(text));
      }}
      onBlur={() => setTyped(null)}
    />
  );
}
