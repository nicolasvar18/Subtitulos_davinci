import * as React from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import { toast } from "@ui-sdk/react/toast";
import { useTranslation } from "react-i18next";
import { useSubtitleDocument } from "@/contexts/SubtitleDocumentContext";

/** The end of a word can ring a little past its caption. */
const TAIL_SECONDS = 0.08;

export interface CaptionPlayer {
  /** The transcript's audio is still on this computer. */
  canPlay: boolean;
  /** What is playing, as the `id` it was started with. */
  playing: string | null;
  /** Play a stretch of the transcript, or stop it when it is already playing. */
  toggle: (id: string, start: number, end: number) => void;
  stop: () => void;
}

/** Plays one caption at a time from the transcript's own audio. */
export function useCaptionPlayer(): CaptionPlayer {
  const { t } = useTranslation();
  const { playbackAudio } = useSubtitleDocument();
  const [playing, setPlaying] = React.useState<string | null>(null);
  const audioRef = React.useRef<HTMLAudioElement | null>(null);
  const frameRef = React.useRef(0);

  const path = playbackAudio?.path ?? null;
  const offset = playbackAudio?.offset ?? 0;

  const stop = React.useCallback(() => {
    cancelAnimationFrame(frameRef.current);
    audioRef.current?.pause();
    setPlaying(null);
  }, []);

  React.useEffect(() => {
    if (!path) return;
    const audio = new Audio(convertFileSrc(path));
    audio.preload = "metadata";
    audioRef.current = audio;
    return () => {
      cancelAnimationFrame(frameRef.current);
      audio.pause();
      audio.removeAttribute("src");
      audio.load();
      audioRef.current = null;
      setPlaying(null);
    };
  }, [path]);

  const toggle = React.useCallback(
    (id: string, start: number, end: number) => {
      const audio = audioRef.current;
      if (!audio) return;
      const wasPlaying = playing === id;
      stop();
      if (wasPlaying) return;

      const stopAt = end - offset + TAIL_SECONDS;
      const watch = () => {
        if (audio.ended || audio.currentTime >= stopAt) stop();
        else frameRef.current = requestAnimationFrame(watch);
      };
      audio.currentTime = Math.max(0, start - offset);
      setPlaying(id);
      audio.play().then(
        () => {
          frameRef.current = requestAnimationFrame(watch);
        },
        (error: unknown) => {
          // Pausing before it has started rejects too, and that is no failure.
          if (error instanceof DOMException && error.name === "AbortError") return;
          console.error("Playing the caption failed:", error);
          setPlaying(null);
          toast.error(t("subtitles.play.failed.title"), { description: t("subtitles.play.failed.message") });
        },
      );
    },
    [offset, playing, stop, t],
  );

  return React.useMemo(
    () => ({ canPlay: path !== null, playing, toggle, stop }),
    [path, playing, stop, toggle],
  );
}
