type Screen = { getByRole(role: 'button', name: string): { tap(): Promise<unknown> } };

/** Show the canvas at the width of a device. The widths are in the menu of the editor, which stays open. */
export async function showOn(screen: Screen, device: string): Promise<void> {
  await screen.getByRole('button', 'Menu').tap();
  await screen.getByRole('button', device).tap();
  await screen.getByRole('button', 'Menu').tap();
}
