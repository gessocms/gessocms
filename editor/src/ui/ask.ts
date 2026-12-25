import { render, type VNode } from 'preact';

/** Show a dialog above everything else until it answers. */
export function ask<T>(view: (answer: (value?: T) => void) => VNode): Promise<T | undefined> {
  const place = document.body.appendChild(document.createElement('div'));
  return new Promise((resolve) => {
    const answer = (value?: T) => {
      render(null, place);
      place.remove();
      resolve(value);
    };
    render(view(answer), place);
  });
}
