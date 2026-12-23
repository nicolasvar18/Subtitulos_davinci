import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

type Task = () => Promise<boolean>;

const tasks = new Set<Task>();

/**
 * Do this before the app closes. The answer is false when something could not
 * be saved, and the app then stays open once. Returns how to take it back.
 */
export function beforeClosing(task: Task): () => void {
  tasks.add(task);
  return () => void tasks.delete(task);
}

/** One after the other, up to the first that could not save. */
async function finishAll(): Promise<boolean> {
  for (const task of tasks) {
    try {
      if (!(await task())) return false;
    } catch (error) {
      console.error("Closing the app:", error);
    }
  }
  return true;
}

/** The app waits up to three seconds for this answer (`quitting.rs`). */
export async function listenForClosing(): Promise<void> {
  await listen("app-closing", async () => {
    await invoke("ready_to_close", { saved: await finishAll() });
  });
}
