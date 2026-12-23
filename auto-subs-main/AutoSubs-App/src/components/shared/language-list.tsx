import * as React from "react";
import { Check } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Command, CommandEmpty, CommandInput, CommandItem, CommandList } from "@/components/kit";
import { languageOptions, matchesLanguage } from "@/lib/language-names";
import { cn } from "@/lib/utils";

interface LanguageListProps {
  /** Language codes with a check. Picking one more or fewer is up to `onPick`. */
  selected: readonly string[];
  onPick: (code: string) => void;
  /** Only these languages. Every one by default. */
  codes?: readonly string[];
  /** Puts "Auto" first, as the code `auto`. */
  withAuto?: boolean;
  disabled?: (code: string) => boolean;
  /** Shown quieter, for languages the chosen model doesn't know. */
  dimmed?: (code: string) => boolean;
  searchLabel?: string;
  /** A control at the end of the search field. */
  endControl?: React.ReactNode;
  /** More help under "No language found". */
  notFound?: React.ReactNode;
  inputRef?: React.Ref<HTMLInputElement>;
  className?: string;
}

/** A searchable list of languages, for one choice or several. */
export function LanguageList({
  selected,
  onPick,
  codes,
  withAuto = false,
  disabled,
  dimmed,
  searchLabel,
  endControl,
  notFound,
  inputRef,
  className,
}: LanguageListProps) {
  const { t, i18n } = useTranslation();
  const field = React.useRef<HTMLInputElement>(null);
  React.useImperativeHandle(inputRef, () => field.current as HTMLInputElement);
  // What was chosen when the list opened goes first, and nothing moves while it is open.
  const [chosen] = React.useState(selected);
  const options = React.useMemo(() => {
    const isChosen = (option: { value: string }) => chosen.includes(option.value);
    const every = languageOptions(i18n.language, codes);
    return [...every.filter(isChosen), ...every.filter((option) => !isChosen(option))];
  }, [i18n.language, codes, chosen]);
  const all = withAuto
    ? [{ value: "auto", label: t("actionBar.common.auto"), keywords: ["auto"] }, ...options]
    : options;

  return (
    <Command
      className={className}
      filter={matchesLanguage}
      onAction={(code) => {
        onPick(code);
        // The next name typed replaces this one.
        field.current?.select();
      }}
    >
      <CommandInput
        ref={field}
        placeholder={searchLabel ?? t("actionBar.language.searchSourcePlaceholder")}
        endControl={endControl}
      />
      <CommandEmpty className="p-0">
        <div className="px-4 py-3 text-center">
          <p className="text-sm text-muted-foreground">{t("actionBar.language.noLanguageFound")}</p>
          {notFound}
        </div>
      </CommandEmpty>
      <CommandList>
        {all.map((option) => {
          const isSelected = selected.includes(option.value);
          return (
            <CommandItem
              key={option.value}
              value={option.value}
              label={option.label}
              keywords={option.keywords}
              disabled={disabled?.(option.value)}
              aria-current={isSelected || undefined}
              className={cn(dimmed?.(option.value) && "opacity-50")}
            >
              <Check aria-hidden="true" className={cn("size-4 shrink-0", !isSelected && "opacity-0")} />
              {option.label}
            </CommandItem>
          );
        })}
      </CommandList>
    </Command>
  );
}
