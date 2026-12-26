/**
 * What the block "Find a location" does on a published page. The list of all locations stands in the
 * page. With this script it gets a box that narrows it down, and reads `locations.json` once somebody
 * goes to it. Where a visitor is stays in the browser.
 */
/** Without capitals and accents. */
const fold = (text: string): string => text.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase();

/** `[url, name, street, postcode, town, region, phone, latitude, longitude, services, folder]` */
export type Place = [string, string, string, string, string, string, string, number | null, number | null, string[], string];
export type Spot = { lat: number; lng: number };

const MOST = 12;
let all: Promise<Place[]> | undefined;

const rad = (degrees: number) => (degrees * Math.PI) / 180;

/** Kilometres on the ground. */
export function apart(a: Spot, b: Spot): number {
  const h =
    Math.sin(rad(b.lat - a.lat) / 2) ** 2 +
    Math.cos(rad(a.lat)) * Math.cos(rad(b.lat)) * Math.sin(rad(b.lng - a.lng) / 2) ** 2;
  return 12742 * Math.asin(Math.min(1, Math.sqrt(h)));
}

const at = (place: Place): Spot | undefined => (place[7] === null || place[8] === null ? undefined : { lat: place[7], lng: place[8] });

/** The closest first. Those that nobody gave a position come last. */
export const near = (places: Place[], spot: Spot): Place[] =>
  places
    .map((place) => ({ place, away: at(place) ? apart(at(place)!, spot) : Infinity }))
    .sort((a, b) => a.away - b.away)
    .map(({ place }) => place)
    .slice(0, MOST);

/** Those with every word in their name or address. For a postcode without one, those with the closest number. */
export function find(places: Place[], query: string): Place[] {
  const words = fold(query).split(/[\s,]+/).filter(Boolean);
  if (!words.length) return [];
  const scored = places.flatMap((place) => {
    const [name, , postcode, town, ...rest] = place.slice(1, 7).map((text) => fold(String(text)));
    const lines = [town, name, postcode, place[2], ...rest].map((text) => fold(String(text)));
    const worth = words.map((word) => {
      const line = lines.findIndex((text) => text.split(/[\s-]+/).some((part) => part.startsWith(word)));
      return line < 0 ? 0 : lines.length - line;
    });
    return worth.includes(0) ? [] : [{ place, worth: worth.reduce((a, b) => a + b, 0) }];
  });
  if (scored.length) return scored.sort((a, b) => b.worth - a.worth).slice(0, MOST).map(({ place }) => place);
  const code = fold(query).replace(/[^a-z0-9]/g, '');
  if (!/^[a-z]{0,2}\d/.test(code) || code.length < 3) return [];
  const close = places.flatMap((place) => {
    const own = fold(place[3]).replace(/[^a-z0-9]/g, '');
    let same = 0;
    while (same < code.length && own[same] === code[same]) same++;
    return same ? [{ place, same, off: Math.abs((parseInt(own, 10) || 0) - (parseInt(code, 10) || 0)) }] : [];
  });
  return close.sort((a, b) => b.same - a.same || a.off - b.off).slice(0, 5).map(({ place }) => place);
}

const load = () =>
  (all ??= fetch('/locations.json')
    .then((res) => (res.ok ? res.json() : Promise.reject(res.status)))
    .then(({ places }) => places)
    // Asked again the next time.
    .catch(() => ((all = undefined), [])));

function start(box: HTMLElement): void {
  const says = (what: string) => box.querySelector(`.x-${what}`)?.textContent ?? '';
  const list = box.querySelector('ul')!;
  const nothing = box.querySelector<HTMLElement>('.x-nothing')!;
  const folder = box.closest('.gesso-addon')?.nextElementSibling?.getAttribute('data-folder') ?? '';
  const service = says('service');
  const before = [...list.children];

  const form = document.createElement('form');
  form.setAttribute('role', 'search');
  form.style.cssText = 'display:flex;flex-wrap:wrap;gap:.75rem;align-items:center';
  const input = document.createElement('input');
  Object.assign(input, { type: 'search', name: 'place', autocomplete: 'postal-code', placeholder: says('asks') });
  input.setAttribute('aria-label', says('asks'));
  input.style.cssText = 'font:inherit;flex:1 1 16rem;min-width:0;padding:.75em 1em;border:1px solid;border-radius:.4em;background:transparent;color:inherit';
  form.append(input);

  const places = async () => (await load()).filter((one: Place) => one[10] === folder && (!service || one[9].includes(service)));
  const show = (found: Place[] | undefined) => {
    nothing.hidden = !found || found.length > 0;
    if (!found) return list.replaceChildren(...before);
    list.replaceChildren(
      ...found.map((place) => {
        const item = document.createElement('li');
        const link = document.createElement('a');
        link.href = place[0];
        link.textContent = place[1];
        const address = document.createElement('span');
        address.textContent = [place[2], `${place[3]} ${place[4]}`.trim()].filter(Boolean).join(', ');
        item.append(link, address);
        if (place[6]) {
          const call = document.createElement('a');
          call.href = `tel:${place[6].replace(/[^\d+]/g, '')}`;
          call.textContent = place[6];
          item.append(call);
        }
        return item;
      }),
    );
  };
  const look = async () => {
    const query = input.value.trim();
    const found = query ? find(await places(), query) : undefined;
    // Somebody typed on while the list was on its way.
    if (query === input.value.trim()) show(found);
  };
  input.addEventListener('focus', load, { once: true });
  input.addEventListener('input', look);
  form.addEventListener('submit', (event) => {
    event.preventDefault();
    void look().then(() => list.querySelector('a')?.focus());
  });
  if (says('here') && 'geolocation' in navigator) {
    const button = document.createElement('button');
    button.type = 'button';
    button.textContent = says('here');
    button.style.cssText = 'font:inherit;padding:.75em 1em;border:1px solid;border-radius:.4em;background:transparent;color:inherit;cursor:pointer';
    button.addEventListener('click', () => {
      button.disabled = true;
      const done = () => (button.disabled = false);
      navigator.geolocation.getCurrentPosition(
        async ({ coords }) => {
          show(near(await places(), { lat: coords.latitude, lng: coords.longitude }));
          done();
        },
        done,
        { timeout: 10_000, maximumAge: 600_000 },
      );
    });
    form.append(button);
  }
  box.prepend(form);
}

if (typeof document !== 'undefined') document.querySelectorAll<HTMLElement>('.x-finder').forEach(start);
