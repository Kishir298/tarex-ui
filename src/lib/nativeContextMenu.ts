/** Prevent the webview's built-in menu while preserving handled app menus. */
export function suppressNativeContextMenu(
  event: Pick<MouseEvent, "defaultPrevented" | "preventDefault">,
): void {
  if (!event.defaultPrevented) event.preventDefault();
}
