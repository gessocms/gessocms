// The words of /features, in every language. {Words in braces} stay on one line, and [words in brackets] are a link.
// `parts` are the entries of the menu too: `name` and `line` stand there. The numbers of `fast` come from src/pages/benchmarks.mjs.
export default {
  en: {
    name: 'Features', line: 'Everything on one page', all: 'All features',
    title: 'Everything Gesso can do. Blazing fast. Gesso.',
    description: 'Blazing-fast pages, editing on the page itself, AI, design, languages, forms, search engines, approval and an API. In one program that needs no plugins for it.',
    headline: 'Everything in it. {Blazing fast.}',
    lead: 'What other systems often add with plugins is already here: one program, for the people who write, design and build.',
    parts: {
      fast: {
        name: 'Blazing fast', line: 'Pages are ready before anybody asks',
        headline: 'Blazing {fast}', lead: 'For your visitors, and for you while you work. We measured these numbers ourselves, and the scripts are public.', more: 'How we measured it',
        rows: [
          ['Finished pages', 'Gesso writes each page when you publish. Nothing is worked out for a visitor: the server only sends it.'],
          ['For your visitors', 'At 500 visits a second, half of the pages were there within about 1.3 thousandths of a second. That is on one computer, without the way through the internet.'],
          ['For you', (home, list) => `With 20,000 posts, the answer for the first screen of the editor took ${home}, and the one for the list of posts ${list}.`],
          ['When you publish', (home, list, publish) => `On a website with 20,000 posts, publishing one of them took ${publish}.`],
          ['And light', 'One program with one folder. It needs no database server beside it.'],
        ],
      },
      editing: {
        name: 'Visual editing', line: 'Click your page and change it',
        headline: 'Edit {the page itself}', lead: 'You see your website as visitors see it. Click a text or a picture, and change it there.', more: 'How to change a text',
        rows: [
          ['Saved while you write', 'There is no save button. Visitors see the old page until you publish.'],
          ['Ready-made sections', 'Add prices, questions, a team or opening hours, and put your own words in. [How sections work]'],
          ['On your phone', 'The same editor, with the same page, on a small screen.'],
          ['A way back', 'Undo what you just did, or bring back a version from the history. [How to go back]'],
        ],
      },
      ai: {
        name: 'AI', line: 'It suggests, you decide',
        headline: 'AI suggests. {You decide.}', lead: 'You see each suggestion before and after. Nothing changes until you keep it.', more: 'What it can help with',
        rows: [
          ['In the editor', 'Ask for a new text, a shorter one, a translation, or a whole page. You use an access key from an AI provider, and pay the provider for it.'],
          ['From an AI app', 'Gesso speaks MCP, the open protocol that Claude, ChatGPT and other AI apps use. What an app suggests waits for you in the editor. [How to connect an app]'],
          ['Only if you want it', 'Without a key, the editor does not mention AI and loads nothing for it.'],
        ],
      },
      design: {
        name: 'Design', line: 'Sections, colors, fonts and layouts',
        headline: 'Your design, {without code}', lead: 'Choose the colors and the font once, and the whole website follows.', more: 'How to design',
        rows: [
          ['Build by dragging', 'Put sections and blocks where you want them, and change space, size and color. You work with the real page.'],
          ['On every screen', 'Look at the page as it is on a phone and a tablet, and change it for them.'],
          ['Dark mode', 'Gesso works out the dark colors from yours, and you can choose each of them yourself. [How dark mode works]'],
          ['Layouts', 'Design one page for all posts, and each post has it by itself. [How layouts work]'],
        ],
      },
      languages: {
        name: 'Languages', line: 'Translate beside the original',
        headline: 'One website, {several languages}', lead: 'Translate each text beside its original.', more: 'How to translate',
        rows: [
          ['You see what is missing', 'A list shows what is not translated yet, and what changed in the original afterwards.'],
          ['With help, if you like', 'The AI suggests the texts that are missing, and you look at them.'],
          ['The editor, too', 'It speaks English, Portuguese and Spanish.'],
        ],
      },
      forms: {
        name: 'Forms', line: 'Messages from your visitors',
        headline: 'Hear from {your visitors}', lead: 'Make a form, put it on a page, and read the answers in Gesso.', more: 'How forms work',
        rows: [
          ['Your own questions', 'For a message, an order, a booking or a registration.'],
          ['By email', 'Get a mail for each message, once your website can send mail.'],
          ['Less spam', 'Every form has a hidden trap for programs. You can turn on Cloudflare Turnstile as well.'],
          ['Gone after a while', 'If you like, Gesso deletes messages after the number of days that you choose.'],
        ],
      },
      search: {
        name: 'Search and sharing', line: 'How you look on Google and in chats',
        headline: 'Look good {on Google}', lead: 'Write how a page appears in the results, and which picture it has when somebody shares it.', more: 'What you can set',
        rows: [
          ['Done by itself', 'The list of your pages for search engines is brought up to date each time you publish.'],
          ['Found as a business', 'The front page tells search engines your address, phone number and opening hours.'],
          ['No dead links', 'If you change the address of a page, the old one leads to the new one. [How addresses work]'],
        ],
      },
      review: {
        name: 'Review and planning', line: 'Approve it, and choose the day',
        headline: 'Approved, {and on time}', lead: 'A second person looks at it, and it goes online on the day you choose.', more: 'Gesso for teams',
        rows: [
          ['Approval', 'If you like, nothing goes online before a second person agreed.'],
          ['A calendar', 'See what is planned, and drag it to another day.'],
          ['Together', 'Several people can write in the same article at the same time.'],
        ],
      },
      api: {
        name: 'Content and API', line: 'Your own content types, REST and GraphQL',
        headline: 'Your content, {anywhere}', lead: 'Everything you publish can be read by other programs, too.', more: 'How the API works',
        rows: [
          ['Your own content types', 'Recipes, events, people, houses: choose the fields, and each entry can get its own page. [How content types work]'],
          ['REST and GraphQL', 'Read what is published without a key. With a key, programs can also write and publish.'],
          ['Webhooks', 'Tell other programs, or a channel in Slack or Discord, when something happens. [How webhooks work]'],
          ['With Astro', 'Use Gesso for the content, and your own website in front of it. [How that works]'],
        ],
      },
    },
    also: { headline: 'Also {in it}', lead: 'You install nothing extra for any of this.' },
    rest: [
      ['Backups', 'Every night after a day with changes, by itself. [How backups work]'],
      ['Moving in', 'From WordPress, Ghost, Webflow and others, with a plan first and a way back. [How moving in works]'],
      ['Roles', 'Five are ready, and you can make your own. [Who may do what]'],
      ['Search on your website', 'A search box for your visitors, without a service from somebody else. [All blocks]'],
      ['Safe', 'Sign in with a passkey or your company account, and see who did what. [How Gesso protects you]'],
    ],
    next: { headline: 'See it {for yourself}', lead: 'Change a page in the playground. You need no account.' },
  },
  'pt-BR': {
    name: 'Funcionalidades', line: 'Tudo em uma página', all: 'Todas as funcionalidades',
    title: 'Tudo o que o Gesso sabe fazer, e muito rápido. Gesso.',
    description: 'Páginas com uma velocidade impressionante, edição na própria página, IA, design, idiomas, formulários, buscadores, aprovação e uma API. Em um só programa.',
    headline: 'Tudo incluído. {Velocidade impressionante.}',
    lead: 'O que outros sistemas muitas vezes acrescentam com plugins já está aqui: um só programa, para quem escreve, desenha e programa.',
    parts: {
      fast: {
        name: 'Velocidade impressionante', line: 'As páginas estão prontas antes do pedido',
        headline: 'Velocidade {impressionante}', lead: 'Para os seus visitantes, e para você enquanto trabalha. Nós mesmos medimos estes números, e os scripts são públicos.', more: 'Como medimos',
        rows: [
          ['Páginas prontas', 'O Gesso escreve cada página quando você publica. Nada é calculado para um visitante: o servidor só a envia.'],
          ['Para os visitantes', 'Com 500 visitas por segundo, metade das páginas chegou em cerca de 1,3 milésimo de segundo. Isso em um só computador, sem o caminho pela internet.'],
          ['Para você', (home, list) => `Com 20.000 posts, a resposta para a primeira tela do editor levou ${home}, e a da lista de posts, ${list}.`],
          ['Ao publicar', (home, list, publish) => `Em um site com 20.000 posts, publicar um deles levou ${publish}.`],
          ['E leve', 'Um programa com uma pasta. Ele não precisa de um servidor de banco de dados ao lado.'],
        ],
      },
      editing: {
        name: 'Edição visual', line: 'Clique na sua página e mude',
        headline: 'Edite {a própria página}', lead: 'Você vê o seu site como os visitantes o veem. Clique em um texto ou em uma imagem, e mude ali mesmo.', more: 'Como mudar um texto (em inglês)',
        rows: [
          ['Salvo enquanto você escreve', 'Não há botão de salvar. Os visitantes veem a página antiga até você publicar.'],
          ['Seções prontas', 'Adicione preços, perguntas, uma equipe ou horários, e coloque as suas palavras. [Como funcionam as seções]'],
          ['No celular', 'O mesmo editor, com a mesma página, em uma tela pequena.'],
          ['Um caminho de volta', 'Desfaça o que acabou de fazer, ou traga uma versão do histórico. [Como voltar]'],
        ],
      },
      ai: {
        name: 'IA', line: 'Ela sugere, você decide',
        headline: 'A IA sugere. {Você decide.}', lead: 'Você vê cada sugestão antes e depois. Nada muda até você aceitar.', more: 'No que ela ajuda (em inglês)',
        rows: [
          ['No editor', 'Peça um texto novo, um mais curto, uma tradução, ou uma página inteira. Você usa uma chave de acesso de um provedor de IA, e paga ao provedor por isso.'],
          ['De um app de IA', 'O Gesso fala MCP, o protocolo aberto que Claude, ChatGPT e outros apps de IA usam. O que um app sugere espera por você no editor. [Como conectar um app]'],
          ['Só se você quiser', 'Sem uma chave, o editor não menciona IA e não carrega nada para ela.'],
        ],
      },
      design: {
        name: 'Design', line: 'Seções, cores, fontes e layouts',
        headline: 'O seu design, {sem código}', lead: 'Escolha as cores e a fonte uma vez, e o site inteiro acompanha.', more: 'Como criar o design (em inglês)',
        rows: [
          ['Monte arrastando', 'Coloque seções e blocos onde quiser, e mude espaço, tamanho e cor. Você trabalha com a página real.'],
          ['Em cada tela', 'Veja a página como ela fica em um celular e em um tablet, e ajuste para eles.'],
          ['Modo escuro', 'O Gesso calcula as cores escuras a partir das suas, e você pode escolher cada uma. [Como funciona o modo escuro]'],
          ['Layouts', 'Desenhe uma página para todos os posts, e cada post já a recebe. [Como funcionam os layouts]'],
        ],
      },
      languages: {
        name: 'Idiomas', line: 'Traduza ao lado do original',
        headline: 'Um site, {vários idiomas}', lead: 'Traduza cada texto ao lado do original.', more: 'Como traduzir (em inglês)',
        rows: [
          ['Você vê o que falta', 'Uma lista mostra o que ainda não foi traduzido, e o que mudou depois no original.'],
          ['Com ajuda, se quiser', 'A IA sugere os textos que faltam, e você confere.'],
          ['O editor também', 'Ele fala inglês, português e espanhol.'],
        ],
      },
      forms: {
        name: 'Formulários', line: 'Mensagens dos seus visitantes',
        headline: 'Ouça {seus visitantes}', lead: 'Faça um formulário, coloque em uma página, e leia as respostas no Gesso.', more: 'Como funcionam os formulários (em inglês)',
        rows: [
          ['As suas perguntas', 'Para uma mensagem, um pedido, uma reserva ou uma inscrição.'],
          ['Por e-mail', 'Receba um e-mail para cada mensagem, assim que o seu site puder enviar e-mails.'],
          ['Menos spam', 'Todo formulário tem uma armadilha escondida para robôs. Você também pode ativar o Cloudflare Turnstile.'],
          ['Apagadas com o tempo', 'Se você quiser, o Gesso exclui as mensagens depois do número de dias que você escolher.'],
        ],
      },
      search: {
        name: 'Busca e compartilhamento', line: 'Como você aparece no Google e em conversas',
        headline: 'Apareça bem {no Google}', lead: 'Escreva como uma página aparece nos resultados, e que imagem ela tem quando alguém compartilha.', more: 'O que você pode definir (em inglês)',
        rows: [
          ['Feito sozinho', 'A lista das suas páginas para os buscadores é atualizada a cada publicação.'],
          ['Encontrado como negócio', 'A página inicial informa aos buscadores o seu endereço, telefone e horário.'],
          ['Sem links quebrados', 'Se você muda o endereço de uma página, o antigo leva ao novo. [Como funcionam os endereços]'],
        ],
      },
      review: {
        name: 'Revisão e planejamento', line: 'Aprove, e escolha o dia',
        headline: 'Aprovado, {e na hora certa}', lead: 'Uma segunda pessoa confere, e entra no ar no dia que você escolher.', more: 'Gesso para equipes',
        rows: [
          ['Aprovação', 'Se você quiser, nada entra no ar antes que uma segunda pessoa concorde.'],
          ['Um calendário', 'Veja o que está planejado, e arraste para outro dia.'],
          ['Em conjunto', 'Várias pessoas podem escrever no mesmo artigo ao mesmo tempo.'],
        ],
      },
      api: {
        name: 'Conteúdo e API', line: 'Seus tipos de conteúdo, REST e GraphQL',
        headline: 'O seu conteúdo, {em qualquer lugar}', lead: 'Tudo o que você publica também pode ser lido por outros programas.', more: 'Como funciona a API (em inglês)',
        rows: [
          ['Seus tipos de conteúdo', 'Receitas, eventos, pessoas, imóveis: escolha os campos, e cada item pode ter a sua página. [Como funcionam os tipos de conteúdo]'],
          ['REST e GraphQL', 'Leia sem chave o que está publicado. Com uma chave, programas também podem escrever e publicar.'],
          ['Webhooks', 'Avise outros programas, ou um canal no Slack ou no Discord, quando algo acontece. [Como funcionam os webhooks]'],
          ['Com o Astro', 'Use o Gesso para o conteúdo, e o seu próprio site na frente. [Como isso funciona]'],
        ],
      },
    },
    also: { headline: 'Também {incluído}', lead: 'Você não instala nada a mais para isto.' },
    rest: [
      ['Backups', 'Toda noite depois de um dia com alterações, sozinhos. [Como funcionam os backups]'],
      ['Mudança', 'Do WordPress, Ghost, Webflow e de outros, com um plano antes e um caminho de volta. [Como funciona a mudança]'],
      ['Funções', 'Cinco já vêm prontas, e você pode criar as suas. [Quem pode fazer o quê]'],
      ['Busca no seu site', 'Uma caixa de busca para os seus visitantes, sem o serviço de terceiros. [Todos os blocos]'],
      ['Seguro', 'Entre com uma chave de acesso ou com a conta da empresa, e veja quem fez o quê. [Como o Gesso protege você]'],
    ],
    next: { headline: 'Veja {com os seus olhos}', lead: 'Mude uma página aqui no site. Você não precisa de conta.' },
  },
  es: {
    name: 'Funciones', line: 'Todo en una página', all: 'Todas las funciones',
    title: 'Todo lo que Gesso sabe hacer, y muy rápido. Gesso.',
    description: 'Páginas con una velocidad asombrosa, edición en la propia página, IA, diseño, idiomas, formularios, buscadores, aprobación y una API. En un solo programa.',
    headline: 'Todo incluido. {Velocidad asombrosa.}',
    lead: 'Lo que otros sistemas suelen añadir con plugins ya está aquí: un solo programa, para quienes escriben, diseñan y programan.',
    parts: {
      fast: {
        name: 'Velocidad asombrosa', line: 'Las páginas están listas antes de pedirlas',
        headline: 'Velocidad {asombrosa}', lead: 'Para tus visitantes, y para ti mientras trabajas. Estos números los medimos nosotros, y los scripts son públicos.', more: 'Cómo lo medimos',
        rows: [
          ['Páginas terminadas', 'Gesso escribe cada página cuando publicas. No se calcula nada para un visitante: el servidor solo la envía.'],
          ['Para los visitantes', 'Con 500 visitas por segundo, la mitad de las páginas llegó en unas 1,3 milésimas de segundo. Eso en un solo equipo, sin el camino por internet.'],
          ['Para ti', (home, list) => `Con 20.000 entradas, la respuesta para la primera pantalla del editor tardó ${home}, y la de la lista de entradas, ${list}.`],
          ['Al publicar', (home, list, publish) => `En un sitio con 20.000 entradas, publicar una de ellas tardó ${publish}.`],
          ['Y ligero', 'Un programa con una carpeta. No necesita un servidor de base de datos al lado.'],
        ],
      },
      editing: {
        name: 'Edición visual', line: 'Haz clic en tu página y cámbiala',
        headline: 'Edita {la propia página}', lead: 'Ves tu sitio como lo ven los visitantes. Haz clic en un texto o en una imagen, y cámbialo ahí mismo.', more: 'Cómo cambiar un texto (en inglés)',
        rows: [
          ['Guardado mientras escribes', 'No hay botón de guardar. Los visitantes ven la página anterior hasta que publicas.'],
          ['Secciones listas', 'Añade precios, preguntas, un equipo u horarios, y pon tus propias palabras. [Cómo funcionan las secciones]'],
          ['En el teléfono', 'El mismo editor, con la misma página, en una pantalla pequeña.'],
          ['Un camino de vuelta', 'Deshaz lo que acabas de hacer, o trae una versión del historial. [Cómo volver]'],
        ],
      },
      ai: {
        name: 'IA', line: 'Sugiere, y tú decides',
        headline: 'La IA sugiere. {Tú decides.}', lead: 'Ves cada sugerencia antes y después. Nada cambia hasta que la aceptas.', more: 'En qué ayuda (en inglés)',
        rows: [
          ['En el editor', 'Pide un texto nuevo, uno más corto, una traducción, o una página entera. Usas una clave de acceso de un proveedor de IA, y le pagas al proveedor por ello.'],
          ['Desde una app de IA', 'Gesso habla MCP, el protocolo abierto que usan Claude, ChatGPT y otras apps de IA. Lo que sugiere una app te espera en el editor. [Cómo conectar una app]'],
          ['Solo si quieres', 'Sin una clave, el editor no menciona la IA y no carga nada para ella.'],
        ],
      },
      design: {
        name: 'Diseño', line: 'Secciones, colores, fuentes y maquetaciones',
        headline: 'Tu diseño, {sin código}', lead: 'Elige los colores y la fuente una vez, y todo el sitio los sigue.', more: 'Cómo diseñar (en inglés)',
        rows: [
          ['Construye arrastrando', 'Pon secciones y bloques donde quieras, y cambia espacio, tamaño y color. Trabajas con la página real.'],
          ['En cada pantalla', 'Mira la página como queda en un teléfono y en una tableta, y ajústala para ellos.'],
          ['Modo oscuro', 'Gesso calcula los colores oscuros a partir de los tuyos, y puedes elegir cada uno. [Cómo funciona el modo oscuro]'],
          ['Maquetaciones', 'Diseña una página para todas las entradas, y cada entrada ya la recibe. [Cómo funcionan las maquetaciones]'],
        ],
      },
      languages: {
        name: 'Idiomas', line: 'Traduce al lado del original',
        headline: 'Un sitio, {varios idiomas}', lead: 'Traduce cada texto al lado de su original.', more: 'Cómo traducir (en inglés)',
        rows: [
          ['Ves lo que falta', 'Una lista muestra lo que todavía no está traducido, y lo que cambió después en el original.'],
          ['Con ayuda, si quieres', 'La IA sugiere los textos que faltan, y tú los revisas.'],
          ['El editor también', 'Habla inglés, portugués y español.'],
        ],
      },
      forms: {
        name: 'Formularios', line: 'Mensajes de tus visitantes',
        headline: 'Escucha a {tus visitantes}', lead: 'Haz un formulario, ponlo en una página, y lee las respuestas en Gesso.', more: 'Cómo funcionan los formularios (en inglés)',
        rows: [
          ['Tus propias preguntas', 'Para un mensaje, un pedido, una reserva o una inscripción.'],
          ['Por correo', 'Recibe un correo por cada mensaje, en cuanto tu sitio pueda enviar correos.'],
          ['Menos spam', 'Cada formulario tiene una trampa oculta para robots. También puedes activar Cloudflare Turnstile.'],
          ['Borrados con el tiempo', 'Si quieres, Gesso elimina los mensajes después del número de días que elijas.'],
        ],
      },
      search: {
        name: 'Búsqueda y difusión', line: 'Cómo te ves en Google y en los chats',
        headline: 'Luce bien {en Google}', lead: 'Escribe cómo aparece una página en los resultados, y qué imagen tiene cuando alguien la comparte.', more: 'Qué puedes definir (en inglés)',
        rows: [
          ['Hecho solo', 'La lista de tus páginas para los buscadores se actualiza cada vez que publicas.'],
          ['Encontrado como negocio', 'La página de inicio da a los buscadores tu dirección, tu teléfono y tu horario.'],
          ['Sin enlaces rotos', 'Si cambias la dirección de una página, la anterior lleva a la nueva. [Cómo funcionan las direcciones]'],
        ],
      },
      review: {
        name: 'Revisión y planificación', line: 'Apruébalo, y elige el día',
        headline: 'Aprobado, {y a tiempo}', lead: 'Una segunda persona lo revisa, y se publica el día que elijas.', more: 'Gesso para equipos',
        rows: [
          ['Aprobación', 'Si quieres, nada se publica antes de que una segunda persona esté de acuerdo.'],
          ['Un calendario', 'Mira lo que está planificado, y arrástralo a otro día.'],
          ['En conjunto', 'Varias personas pueden escribir en el mismo artículo a la vez.'],
        ],
      },
      api: {
        name: 'Contenido y API', line: 'Tus tipos de contenido, REST y GraphQL',
        headline: 'Tu contenido, {en cualquier lugar}', lead: 'Todo lo que publicas también lo pueden leer otros programas.', more: 'Cómo funciona la API (en inglés)',
        rows: [
          ['Tus tipos de contenido', 'Recetas, eventos, personas, casas: elige los campos, y cada elemento puede tener su página. [Cómo funcionan los tipos de contenido]'],
          ['REST y GraphQL', 'Lee sin clave lo que está publicado. Con una clave, los programas también pueden escribir y publicar.'],
          ['Webhooks', 'Avisa a otros programas, o a un canal de Slack o Discord, cuando pasa algo. [Cómo funcionan los webhooks]'],
          ['Con Astro', 'Usa Gesso para el contenido, y tu propio sitio delante. [Cómo funciona eso]'],
        ],
      },
    },
    also: { headline: 'También {incluido}', lead: 'No instalas nada más para esto.' },
    rest: [
      ['Copias de seguridad', 'Cada noche después de un día con cambios, solas. [Cómo funcionan las copias]'],
      ['Mudanza', 'Desde WordPress, Ghost, Webflow y otros, con un plan antes y un camino de vuelta. [Cómo funciona la mudanza]'],
      ['Roles', 'Cinco vienen listos, y puedes crear los tuyos. [Quién puede hacer qué]'],
      ['Búsqueda en tu sitio', 'Un cuadro de búsqueda para tus visitantes, sin el servicio de terceros. [Todos los bloques]'],
      ['Seguro', 'Entra con una clave de acceso o con la cuenta de la empresa, y mira quién hizo qué. [Cómo te protege Gesso]'],
    ],
    next: { headline: 'Míralo {con tus propios ojos}', lead: 'Cambia una página aquí en el sitio. No necesitas una cuenta.' },
  },
};
