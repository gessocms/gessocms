// The small flower shop of /playground: a draft that somebody changes, and beside it what visitors see until it is published.
// Only text ever goes into the page. Nothing is stored or sent, and a reload brings the first shop back.
type Shop = Record<string, string>;

const model = document.querySelector<HTMLElement>('.model')!;
const say: Record<'live' | 'changed' | 'published' | 'nothing' | 'first', string> = JSON.parse(model.dataset.say!);
const [mine, theirs] = model.querySelectorAll<HTMLElement>('.shop');
const status = model.querySelector<HTMLElement>('.state')!;
const colors = [...model.querySelectorAll<HTMLInputElement>('[type=radio]')];
const texts = (shop: HTMLElement) => [...shop.querySelectorAll<HTMLElement>('[data-text]')];

let draft: Shop = Object.fromEntries([...texts(theirs).map((el) => [el.dataset.text, el.textContent]), ['color', theirs.dataset.color]]);
let live = draft;
const before: Shop[] = [];

function show(shop: HTMLElement, now: Shop) {
  shop.dataset.color = now.color;
  for (const el of texts(shop)) {
    const text = now[el.dataset.text!];
    el.textContent = text;
    // What is changed here, and then what it says.
    if (el.dataset.name) el.setAttribute('aria-label', `${el.dataset.name}: ${text}`);
  }
}
const changed = () => Object.keys(live).filter((key) => live[key] !== draft[key]);

function tell(state: keyof typeof say) {
  status.dataset.state = state;
  // Read out only when it says something else.
  const words = status.lastElementChild!;
  if (words.textContent !== say[state]) words.textContent = say[state];
}
function draw() {
  show(mine, draft);
  for (const one of colors) one.checked = one.value === draft.color;
  tell(changed().length ? 'changed' : 'live');
}
function change(key: string, text: string) {
  if (draft[key] === text) return;
  before.push(draft);
  draft = { ...draft, [key]: text };
  draw();
}

/** A field in the place of the text. Enter or a click elsewhere keeps what it says, Escape and an empty field do not. */
function edit(button: HTMLElement) {
  const field = document.createElement('textarea');
  field.className = button.className;
  field.rows = 1;
  field.maxLength = 80;
  field.value = button.textContent!;
  field.setAttribute('aria-label', button.dataset.name!);
  const grow = () => {
    field.style.height = 'auto';
    field.style.height = `${field.scrollHeight}px`;
  };
  let open = true;
  const close = (keep: boolean, back: boolean) => {
    if (!open) return;
    open = false;
    const text = field.value.replace(/\s+/g, ' ').trim();
    field.remove();
    button.hidden = false;
    if (keep && text) change(button.dataset.text!, text);
    if (back) button.focus();
  };
  field.addEventListener('input', grow);
  field.addEventListener('blur', () => close(true, false));
  field.addEventListener('keydown', (event) => {
    if (event.isComposing || (event.key !== 'Enter' && event.key !== 'Escape')) return;
    event.preventDefault();
    close(event.key === 'Enter', true);
  });
  button.hidden = true;
  button.after(field);
  grow();
  field.focus();
  field.select();
}
for (const button of texts(mine)) button.addEventListener('click', () => edit(button));
for (const one of colors) one.addEventListener('change', () => change('color', one.value));

model.querySelector('.undo')!.addEventListener('click', () => {
  if (!before.length) return tell('first');
  draft = before.pop()!;
  draw();
});

model.querySelector('.publish')!.addEventListener('click', () => {
  const keys = changed();
  if (!keys.length) return tell('nothing');
  const named = (shop: Shop, key: string) => (key === 'color' ? colors.find((one) => one.value === shop.color)!.parentElement!.textContent!.trim() : shop[key]);
  const table = model.querySelector('table')!;
  table.tBodies[0].replaceChildren(...keys.map((key) => {
    const row = document.createElement('tr');
    for (const shop of [live, draft]) row.insertCell().textContent = named(shop, key);
    return row;
  }));
  table.hidden = false;
  model.querySelector<HTMLElement>('.waits')!.hidden = true;
  live = draft;
  show(theirs, live);
  for (const el of texts(theirs)) el.classList.toggle('new', keys.includes(el.dataset.text!));
  tell('published');
});

// A browser that comes back to the page remembers which color was chosen, but not the shop.
draw();
