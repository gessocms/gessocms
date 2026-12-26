export const DESK = 'gesso:desk';

/** For screens that settled something: read the list of what waits again now. */
export const deskChanged = () => void dispatchEvent(new Event(DESK));
