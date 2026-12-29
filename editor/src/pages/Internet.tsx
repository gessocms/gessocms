import { render } from 'preact';
import { can } from '../state/role';
import { Dialog } from '../ui/controls';
import { t } from '../words';
import './internet.css';

const SERVER = 'https://docs.gessocms.com/run/internet/';

/** The two ways from one's own computer to visitors, the one without a server first, and what each of them cannot do. */
function Internet({ close }: { close: () => void }) {
  return <Dialog title={t('pages.start.to_internet')} onDismiss={close}>
    <div class="ways">
      <section aria-labelledby="way-host">
        <h3 id="way-host">{t('pages.Internet.without_a_server')}</h3>
        <p>{t('pages.Internet.gesso_stays_here')}</p>
        <ul>
          <li>{t('pages.Internet.you_need_an_account')}</li>
          <li>{t('pages.Internet.works_there')}</li>
          <li>{t('pages.Internet.does_not_work_there')}</li>
        </ul>
        {can('manageSettings')
          ? <a class="g-button g-button--primary" href="?tab=Site%20settings&part=deploy">{t('pages.Internet.choose_a_host')}</a>
          : <p>{t('pages.Internet.an_owner_chooses')}</p>}
      </section>
      <section aria-labelledby="way-server">
        <h3 id="way-server">{t('pages.Internet.on_a_server')}</h3>
        <p>{t('pages.Internet.gesso_runs_there')}</p>
        <ul>
          <li>{t('pages.Internet.you_need_a_server')}</li>
          <li>{t('pages.Internet.everything_works')}</li>
        </ul>
        <a class="g-button" href={SERVER} target="_blank" rel="noopener noreferrer">{t('pages.Internet.read_how')}</a>
      </section>
    </div>
  </Dialog>;
}

/** Over whatever screen asks. */
export function show() {
  const box = document.body.appendChild(document.createElement('div'));
  const close = () => {
    render(null, box);
    box.remove();
  };
  render(<Internet close={close} />, box);
}
