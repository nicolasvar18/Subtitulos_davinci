import { Menu, Submenu } from "@tauri-apps/api/menu";
import { platform } from "@tauri-apps/plugin-os";
import i18n from "@/i18n";

const app = "Subtítulos DaVinci";
const line = { item: "Separator" } as const;

/**
 * Shows the menu bar of macOS in the language of the app. The one that Tauri makes has the
 * same items, in English. On Windows and Linux the app has no menu bar.
 */
export async function showMenuBar(language: string): Promise<void> {
  if (platform() !== "macos") return;
  const t = i18n.getFixedT(language);
  const closeWindow = { item: "CloseWindow", text: t("menuBar.closeWindow") } as const;
  const windows = await Submenu.new({
    text: t("menuBar.window"),
    items: [
      { item: "Minimize", text: t("menuBar.minimize") },
      { item: "Maximize", text: t("menuBar.zoom") },
      line,
      closeWindow,
    ],
  });
  const help = await Submenu.new({ text: t("menuBar.help"), items: [] });
  const menu = await Menu.new({
    items: [
      await Submenu.new({
        text: app,
        items: [
          { item: { About: null }, text: t("menuBar.about", { app }) },
          line,
          { item: "Services", text: t("menuBar.services") },
          line,
          { item: "Hide", text: t("menuBar.hide", { app }) },
          { item: "HideOthers", text: t("menuBar.hideOthers") },
          line,
          // Not the ready-made one, which ends the app before the last edits are
          // saved. `quitting.rs` answers this one.
          { id: "quit", text: t("menuBar.quit", { app }), accelerator: "Cmd+Q" },
        ],
      }),
      await Submenu.new({ text: t("menuBar.file"), items: [closeWindow] }),
      await Submenu.new({
        text: t("menuBar.edit"),
        items: [
          { item: "Undo", text: t("menuBar.undo") },
          { item: "Redo", text: t("menuBar.redo") },
          line,
          { item: "Cut", text: t("menuBar.cut") },
          { item: "Copy", text: t("menuBar.copy") },
          { item: "Paste", text: t("menuBar.paste") },
          { item: "SelectAll", text: t("menuBar.selectAll") },
        ],
      }),
      await Submenu.new({
        text: t("menuBar.view"),
        items: [{ item: "Fullscreen", text: t("menuBar.fullscreen") }],
      }),
      windows,
      help,
    ],
  });
  if (i18n.language !== language) return; // it changed again meanwhile
  await menu.setAsAppMenu();
  await windows.setAsWindowsMenuForNSApp();
  await help.setAsHelpMenuForNSApp();
}
