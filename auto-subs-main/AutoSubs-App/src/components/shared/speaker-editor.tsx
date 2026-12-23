import { Check } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Label, Segmented, Input, Tooltip } from "@/components/kit";
import { cn } from "@/lib/utils";
import type { Speaker } from "@/types";

const SPEAKER_COLORS = ["#ef4444", "#f97316", "#eab308", "#22c55e", "#06b6d4", "#3b82f6", "#8b5cf6", "#ec4899"];
const STYLES: Speaker["style"][] = ["None", "Fill", "Outline"];
/** What the Resolve script reads as "a new track just for this speaker". */
const OWN_TRACK = "0";

/**
 * One speaker's name, caption colour and (with Resolve connected) whether
 * their captions get a track of their own. Laid out to sit inside a row that
 * has opened in place.
 */
export function SpeakerEditor({
  speaker,
  onChange,
  offerTrack = false,
}: {
  speaker: Speaker;
  onChange: (speaker: Speaker) => void;
  /** Only Text+ titles can go to a track per speaker. */
  offerTrack?: boolean;
}) {
  const { t } = useTranslation();
  const style = speaker.style || "None";
  const color = speaker.color || "#000000";
  const styleLabel: Record<Speaker["style"], string> = {
    None: t("speakerEditor.colors.none"),
    Fill: t("speakerEditor.colors.fill"),
    Outline: t("speakerEditor.colors.outline"),
  };

  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-col gap-2">
        <Label>{t("speakerEditor.name")}</Label>
        <Input
          value={speaker.name}
          onChange={(e) => onChange({ ...speaker, name: e.target.value })}
          placeholder={t("speakerEditor.namePlaceholder")}
          aria-label={t("speakerEditor.name")}
        />
      </div>

      <div className="flex flex-col gap-2">
        <Label>{t("speakerEditor.style")}</Label>
        <Segmented<Speaker["style"]>
          aria-label={t("speakerEditor.style")}
          value={style}
          onValueChange={(value) => onChange({ ...speaker, style: value })}
          options={STYLES.map((value) => ({ value, label: styleLabel[value] }))}
        />
        {style !== "None" && (
          <div className="flex flex-wrap items-center gap-2 pt-1">
            {SPEAKER_COLORS.map((preset) => (
              <button
                key={preset}
                type="button"
                aria-label={preset}
                aria-pressed={color === preset}
                className="flex size-6 items-center justify-center rounded-full ring-offset-2 ring-offset-background focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[hsl(var(--signal))] aria-pressed:ring-2 aria-pressed:ring-foreground/70"
                style={{ backgroundColor: preset }}
                onClick={() => onChange({ ...speaker, color: preset })}
              >
                {color === preset && <Check className="size-3.5 text-white drop-shadow" />}
              </button>
            ))}
            {/* Any other colour, e.g. a brand colour. */}
            <label
              className="relative flex size-6 cursor-pointer items-center justify-center overflow-hidden rounded-full border border-dashed border-muted-foreground/50 text-xs text-muted-foreground"
            >
              <span aria-hidden>+</span>
              <Tooltip label={color}>
                <input
                  type="color"
                  value={color}
                  onChange={(e) => onChange({ ...speaker, color: e.target.value })}
                  className="absolute inset-0 cursor-pointer opacity-0"
                  aria-label={t("speakerEditor.customColor")}
                />
              </Tooltip>
            </label>
          </div>
        )}
      </div>

      {offerTrack && (
        <div className="flex flex-col gap-2">
          <Label>{t("speakerEditor.outputTrack")}</Label>
          <Segmented<"shared" | "own">
            aria-label={t("speakerEditor.outputTrack")}
            // Transcripts from before captions always got a new track can
            // name an existing one. Each of those gets a new track too.
            value={speaker.track ? "own" : "shared"}
            onValueChange={(value) => onChange({ ...speaker, track: value === "own" ? OWN_TRACK : "" })}
            options={[
              { value: "shared", label: t("speakerEditor.track.shared") },
              { value: "own", label: t("speakerEditor.track.own") },
            ]}
          />
        </div>
      )}
    </div>
  );
}

/** A speaker's colour as a small swatch: filled, outlined, or hollow. */
export function SpeakerSwatch({ speaker, className }: { speaker?: Speaker; className?: string }) {
  return (
    <span
      aria-hidden
      className={cn("size-2.5 shrink-0 rounded-full border", className)}
      style={{
        backgroundColor: !speaker || speaker.style === "None" ? "transparent" : speaker.color,
        borderColor: speaker?.color || "currentColor",
      }}
    />
  );
}
