// The words that all pages below /compare share, in every language: the headings, and what is true of Gesso. What is true of the other product is in the file of its page.
// [Words in brackets] are a link. PRICE is the price of the smallest plan, from src/words.

/** The rows of the table, in this order. */
export const ROWS = ['what', 'edits', 'visual', 'cost', 'license', 'runs', 'languages', 'roles', 'api', 'ai', 'addons', 'backups', 'leave'];

/** The page of the docs that says so. The license and the price lead elsewhere. */
export const GESSO = {
  what: 'run/first-site', edits: 'write/change-a-text', visual: 'write/sections', runs: 'run/install', languages: 'write/translate', roles: 'run/approval',
  api: 'build/content-api', ai: 'write/claude', addons: 'run/addons', backups: 'run/backup', leave: 'run/take-along',
};

export default {
  en: {
    by: (day) => `Written by the people who make Gesso. [Checked on ${day}]`,
    chooseGesso: 'Choose Gesso if', chooseOther: (name) => `Choose ${name} if`,
    table: 'Side by side', tableLead: 'The links lead to where each product says it itself.', caption: (name) => `Gesso and ${name}, point by point`,
    rows: {
      what: 'What it is', edits: 'Who edits, and how', visual: 'Editing on the page', cost: 'What it costs', license: 'License', runs: 'What it runs on',
      languages: 'More than one language', roles: 'Roles and approval', api: 'For programs', ai: 'AI', addons: 'Add-ons', backups: 'Backups', leave: 'Moving away again',
    },
    gesso: {
      what: 'A program for making and running a website. It comes with [finished sites to start from], and writes the pages itself.',
      edits: 'Everybody you invite to write, [on the page itself], in the browser of a computer or a phone.',
      visual: 'Yes. You click a text and change it, and build pages from [ready-made sections].',
      cost: 'Free on your own server. Hosted by us from PRICE a month. [Prices]',
      license: '[AGPL], version 3. If others use a version that you changed over a network, you offer them its source.',
      runs: '[One program] for Linux, macOS, Windows or Docker. The database is a file in its folder.',
      languages: 'Built in. You [translate] pages, posts, the menu and forms beside the original.',
      roles: 'Five roles, and roles of your own. If you like, a [second person has to approve] what goes live.',
      api: '[REST and GraphQL] for what is published. With a key, programs can write too.',
      ai: '[An AI app that you use already], or a key of your own. It suggests, and nothing goes live until a person has kept it.',
      addons: 'Some tools come with it. Others you [add from a file]. There is no store, and very few exist.',
      backups: '[By itself], in the night after a day with changes. Keep a copy on another computer as well.',
      leave: '[One ZIP] with all of your content as Markdown and JSON, and your pictures and files.',
    },
    speed: 'Speed is not in this table. It has [a page of its own].',
    back: ['The way back', 'As long as nobody has worked on what came in, you can [take the whole import back].'],
    checked: (day) => `Checked on {${day}}`,
    checkedLead: (name) => `What we say about ${name} is from its own pages, as they were on that day.`,
    official: 'Its own pages', wrong: 'Something wrong?', tell: '[Tell us], and we correct it.',
    names: 'The names of other products belong to their owners. They are not connected with Gesso.',
    next: 'See for yourself', nextLead: 'Try the editor in your browser, or put Gesso on your computer.',
  },
  'pt-BR': {
    by: (day) => `Escrito por quem faz o Gesso. [Conferido em ${day}]`,
    chooseGesso: 'Escolha o Gesso se', chooseOther: (name) => `Escolha o ${name} se`,
    table: 'Lado a lado', tableLead: 'Os links levam aonde cada produto diz isso com as próprias palavras.', caption: (name) => `Gesso e ${name}, ponto por ponto`,
    rows: {
      what: 'O que é', edits: 'Quem edita, e como', visual: 'Edição na própria página', cost: 'Quanto custa', license: 'Licença', runs: 'Do que precisa para rodar',
      languages: 'Mais de um idioma', roles: 'Funções e aprovação', api: 'Para programas', ai: 'IA', addons: 'Extensões', backups: 'Cópias de segurança', leave: 'Se você quiser sair',
    },
    gesso: {
      what: 'Um programa para fazer e manter um site. Vem com [sites prontos para começar] e escreve as páginas sozinho.',
      edits: 'Todos que você convidar para escrever, [na própria página], no navegador do computador ou do celular.',
      visual: 'Sim. Você clica em um texto e muda, e monta páginas com [seções prontas].',
      cost: 'Grátis no seu servidor. Hospedado por nós, a partir de PRICE por mês. [Preços]',
      license: '[AGPL], versão 3. Se outras pessoas usam pela rede uma versão que você alterou, você oferece a elas o código-fonte.',
      runs: '[Um programa] para Linux, macOS, Windows ou Docker. O banco de dados é um arquivo na pasta dele.',
      languages: 'Já vem pronto. Você [traduz] páginas, posts, o menu e os formulários ao lado do original.',
      roles: 'Cinco funções, e funções suas. Se você quiser, uma [segunda pessoa precisa aprovar] o que entra no ar.',
      api: '[REST e GraphQL] para o que está publicado. Com uma chave, programas também podem escrever.',
      ai: '[Um app de IA que você já usa], ou uma chave sua. Ele sugere, e nada entra no ar até uma pessoa manter.',
      addons: 'Algumas ferramentas já vêm junto. Outras você [adiciona de um arquivo]. Não há loja, e existem muito poucas.',
      backups: '[Sozinho], na noite depois de um dia com alterações. Guarde também uma cópia em outro computador.',
      leave: '[Um ZIP] com todo o seu conteúdo em Markdown e JSON, e suas imagens e seus arquivos.',
    },
    speed: 'A velocidade não está nesta tabela. Ela tem [uma página só dela].',
    back: ['O caminho de volta', 'Enquanto ninguém tiver mexido no que chegou, você pode [reverter a importação inteira].'],
    checked: (day) => `Conferido em {${day}}`,
    checkedLead: (name) => `O que dizemos sobre o ${name} vem das páginas dele, como estavam nesse dia.`,
    official: 'As páginas dele', wrong: 'Algo está errado?', tell: '[Conte para nós], e corrigimos.',
    names: 'Os nomes de outros produtos pertencem aos seus donos. Eles não têm ligação com o Gesso.',
    next: 'Veja você mesmo', nextLead: 'Experimente o editor no navegador, ou coloque o Gesso no seu computador.',
  },
  es: {
    by: (day) => `Escrito por quienes hacen Gesso. [Comprobado el ${day}]`,
    chooseGesso: 'Elige Gesso si', chooseOther: (name) => `Elige ${name} si`,
    table: 'Uno al lado del otro', tableLead: 'Los enlaces llevan adonde cada producto lo dice con sus propias palabras.', caption: (name) => `Gesso y ${name}, punto por punto`,
    rows: {
      what: 'Qué es', edits: 'Quién edita, y cómo', visual: 'Editar en la propia página', cost: 'Cuánto cuesta', license: 'Licencia', runs: 'Qué necesita para funcionar',
      languages: 'Más de un idioma', roles: 'Roles y aprobación', api: 'Para programas', ai: 'IA', addons: 'Complementos', backups: 'Copias de seguridad', leave: 'Si quieres irte',
    },
    gesso: {
      what: 'Un programa para hacer y mantener un sitio. Trae [sitios terminados para empezar] y escribe él mismo las páginas.',
      edits: 'Todas las personas que invites a escribir, [en la propia página], en el navegador de un equipo o de un teléfono.',
      visual: 'Sí. Haces clic en un texto y lo cambias, y montas páginas con [secciones ya hechas].',
      cost: 'Gratis en tu servidor. Alojado por nosotros, desde PRICE al mes. [Precios]',
      license: '[AGPL], versión 3. Si otras personas usan por la red una versión que cambiaste, les ofreces su código fuente.',
      runs: '[Un programa] para Linux, macOS, Windows o Docker. La base de datos es un archivo en su carpeta.',
      languages: 'Viene incluido. [Traduces] páginas, entradas, el menú y los formularios al lado del original.',
      roles: 'Cinco roles, y roles tuyos. Si quieres, una [segunda persona tiene que aprobar] lo que se publica.',
      api: '[REST y GraphQL] para lo que está publicado. Con una clave, los programas también pueden escribir.',
      ai: '[Una app de IA que ya usas], o una clave tuya. Sugiere, y nada se publica hasta que una persona lo conserva.',
      addons: 'Trae algunas herramientas. Otras las [añades desde un archivo]. No hay tienda, y existen muy pocas.',
      backups: '[Por sí solo], en la noche después de un día con cambios. Guarda también una copia en otro equipo.',
      leave: '[Un ZIP] con todo tu contenido en Markdown y JSON, y tus imágenes y archivos.',
    },
    speed: 'La velocidad no está en esta tabla. Tiene [una página propia].',
    back: ['El camino de vuelta', 'Mientras nadie haya trabajado en lo que llegó, puedes [revertir la importación entera].'],
    checked: (day) => `Comprobado el {${day}}`,
    checkedLead: (name) => `Lo que decimos de ${name} sale de sus propias páginas, tal como estaban ese día.`,
    official: 'Sus propias páginas', wrong: '¿Hay algo mal?', tell: '[Dínoslo], y lo corregimos.',
    names: 'Los nombres de otros productos pertenecen a sus dueños. No tienen relación con Gesso.',
    next: 'Míralo tú', nextLead: 'Prueba el editor en tu navegador, o pon Gesso en tu equipo.',
  },
};
