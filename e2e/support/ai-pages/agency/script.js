addEventListener('load', () => {
  document.body.classList.add('loaded');
  document.querySelectorAll('.reveal').forEach((el) => el.classList.add('is-visible'));
  document.querySelectorAll('[data-target]').forEach((el) => { el.textContent = el.dataset.target; });
});
