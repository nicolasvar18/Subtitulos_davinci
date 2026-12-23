import type { ReactElement } from "react";
import { ArrowUpRight, ShieldCheck } from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  Dialog,
  DialogContent,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
  Label,
  Notice,
  Slab,
} from "@/components/kit";
import { ResolveConnectSteps } from "@/components/shared/resolve-connect-steps";
import { KEYS } from "@/lib/shortcuts";

/** Who made what this app is built on. The names are proper names, so they are not translated. */
const CREDITS = [
  { id: "autosubs", name: "AutoSubs, Tom Moroney", license: "MIT", url: "https://github.com/tmoroney/auto-subs" },
  { id: "parakeet", name: "Parakeet TDT 0.6B v3, NVIDIA", license: "CC BY 4.0", url: "https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3" },
  { id: "whisper", name: "Whisper, OpenAI", license: "MIT", url: "https://github.com/openai/whisper" },
  { id: "vad", name: "Silero VAD, Silero Team", license: "MIT", url: "https://github.com/snakers4/silero-vad" },
];

const SHORTCUTS: Array<{ label: string; keys: string[][] }> = [
  { label: "help.keys.choose", keys: [["↑"], ["↓"]] },
  { label: "help.keys.edit", keys: [["↵"]] },
  { label: "subtitles.play.start", keys: [["␣"]] },
  { label: "subtitles.captionActions.split", keys: [[KEYS.modifier, "↵"]] },
  { label: "subtitles.captionActions.merge", keys: [[KEYS.modifier, "J"]] },
  { label: "help.keys.moveWord", keys: [[KEYS.modifier, "↑"], [KEYS.modifier, "↓"]] },
  { label: "subtitles.captionActions.deleteCaption", keys: [["⌫"]] },
  { label: "help.keys.review", keys: [[KEYS.alt, "↑"], [KEYS.alt, "↓"]] },
  { label: "subtitles.review.markReviewed", keys: [[KEYS.alt, "↵"]] },
  { label: "subtitles.searchAria", keys: [[KEYS.modifier, "F"]] },
  { label: "workspace.undo", keys: [[KEYS.modifier, "Z"]] },
  { label: "workspace.redo", keys: [[KEYS.modifier, KEYS.shift, "Z"]] },
];

export function HelpDialog({ trigger }: { trigger: ReactElement }) {
  const { t } = useTranslation();

  return (
    <Dialog>
      <DialogTrigger render={trigger} />
      <DialogContent initialFocus="content" data-region="help-dialog">
        <DialogHeader>
          <DialogTitle>{t("settings.help")}</DialogTitle>
        </DialogHeader>

        <section className="flex flex-col gap-3">
          <Label>{t("help.resolve")}</Label>
          <ResolveConnectSteps />
        </section>

        <section className="flex flex-col gap-3">
          <Label>{t("help.keys.title")}</Label>
          <dl className="flex flex-col gap-1.5 text-[13px]">
            {SHORTCUTS.map(({ label, keys }) => (
              <div key={label} className="flex items-baseline justify-between gap-4">
                <dt className="min-w-0 text-muted-foreground">{t(label)}</dt>
                <dd className="flex shrink-0 items-center gap-1.5">
                  {keys.map((combination) => (
                    <kbd
                      key={combination.join()}
                      className="rounded-md border bg-slab px-1.5 py-0.5 font-mono text-[11px] leading-none"
                    >
                      {combination.join(" ")}
                    </kbd>
                  ))}
                </dd>
              </div>
            ))}
          </dl>
        </section>

        <section className="flex flex-col gap-3">
          <Label>{t("help.madeWith")}</Label>
          <Slab tone="flat" className="flex flex-col rounded-2xl p-1">
            {CREDITS.map(({ id, name, license, url }) => (
              <a
                key={id}
                href={url}
                target="_blank"
                rel="noopener noreferrer"
                className="flex items-center gap-3 rounded-xl px-3 py-2 text-[13px] hover:bg-accent focus-visible:outline focus-visible:outline-2 focus-visible:outline-[hsl(var(--signal))]"
              >
                <span className="min-w-0 flex-1">
                  {name}
                  <span className="block text-xs text-muted-foreground">
                    {id === "autosubs" ? `${t("help.basedOn")} · ${license}` : license}
                  </span>
                </span>
                <ArrowUpRight className="size-4 shrink-0 opacity-70" aria-hidden="true" />
              </a>
            ))}
          </Slab>
          <Notice icon={<ShieldCheck />}>{t("help.local")}</Notice>
        </section>
      </DialogContent>
    </Dialog>
  );
}
