/** The address of one view of the screen with all locations. On its own, because many screens lead there. */
export const viewUrl = (view: string) => '?tab=Locations' + (view && '&view=' + view);
