/** The page in French, the same shape as the English one. */
import { docsUrl, releasesUrl, repoUrl } from '../links';
import type { Copy } from './en';

export const fr: Copy = {
  meta: {
    title: 'Flottille : une flotte d’agents de code, sur votre propre machine',
    description:
      'Flottille fait tourner les agents de code que vous utilisez déjà, sur votre machine Linux, du ticket à sa spec, puis à la pull request : chacun dans des worktrees git préparés pour lui, avec seulement les outils que Flottille lui donne, chaque appel par un seul point de contrôle, et les agents qu’il lance rattachés à lui pour qu’aucun ne se perde.',
  },
  skip: 'Aller au contenu',
  nav: {
    main: 'Navigation principale',
    links: [
      { label: 'Fenêtre', href: '#demo' },
      { label: 'Specs', href: '#specs' },
      { label: 'L’arbre', href: '#tree' },
      { label: 'Le contrôle', href: '#gate' },
      { label: 'Workspaces', href: '#workspaces' },
      { label: 'Installer', href: '#install' },
    ],
    theme: 'Changer de thème',
    source: 'Code source sur GitHub',
    cta: 'Installer Flottille',
    menu: 'Ouvrir le menu',
    language: { label: 'English', href: '/', title: 'Read in English' },
  },
  hero: {
    badge: 'En chantier',
    badgeText: 'Flottille 0.2 · Linux x86_64',
    headline: 'Faites tourner une flotte d’agents de code.',
    accent: 'Sans en perdre un seul.',
    lead: 'Flottille fait tourner, sur votre machine, les agents de code que vous utilisez déjà, du ticket à sa spec, puis à la pull request. Chacun travaille dans des worktrees git préparés pour lui, avec seulement les outils que Flottille lui donne. Quand un agent en lance d’autres, ils lui restent rattachés : le parent est prévenu quand un enfant rend compte, échoue, se bloque ou a besoin de lui, et il est réveillé quand rien ne se passe.',
    install: 'Installer Flottille',
    source: 'Le code sur GitHub',
    trust:
      'Linux · démon, CLI, serveur MCP et fenêtre native en Rust · AGPL-3.0 · sans compte, sans login à lui',
  },
  demo: {
    label: 'La fenêtre',
    chapters: {
      session: {
        title: 'Une session',
        caption:
          'Un lead a réparti le travail entre deux workers. L’un a rendu compte, l’autre tourne, et la demande du lead vous attend dans le rail.',
      },
      child: {
        title: 'Un sous-agent',
        caption: 'Ouvrez n’importe quel agent de l’arbre pour le lire. Seul son parent lui écrit.',
      },
      waiting: {
        title: 'Ce qui vous attend',
        caption:
          'Le juge n’a pas voulu autoriser cet appel seul. Il dit pourquoi ; vous refusez ou autorisez.',
      },
      project: {
        title: 'Un projet',
        caption:
          'Trois dépôts, deux workspaces avec une branche dans chacun, une session dans chaque lieu.',
      },
      run: {
        title: 'Une exécution',
        caption: 'Une tâche du projet, lancée depuis la fenêtre, avec sa sortie gardée.',
      },
    },
    note: 'Vraies captures de la fenêtre de Flottille. Les projets, les agents et les conversations sont inventés, et l’agent est un remplaçant scripté.',
    previous: 'Écran précédent',
    next: 'Écran suivant',
  },
  problem: {
    eyebrow: 'Pourquoi Flottille',
    title: 'Un lead lance des workers, puis les perd de vue.',
    lead: 'Un worker finit son tour sans rendre compte. Un autre attend une autorisation que personne ne voit. Un troisième tourne en rond. Le travail reste immobile pendant des heures, parce que personne ne sait ce qui se passe.',
    before: {
      title: 'Des agents dans des terminaux',
      body: 'Un worker arrêté ressemble exactement à un worker qui a fini. Un sous-agent intégré vit dans son parent : personne ne peut l’ouvrir ni lui répondre. Et un agent qui a un shell peut tout faire, alors on finit par le surveiller.',
    },
    after: {
      title: 'Des agents dans Flottille',
      body: 'Chaque agent est un vrai processus que Flottille possède, et chaque enfant une vraie session que vous pouvez ouvrir. Flottille dit au parent ce qui compte et le réveille, et chaque appel d’un agent passe par un seul point de contrôle.',
    },
  },
  loop: {
    eyebrow: 'Comment ça marche',
    title: 'Un travail, de votre message au rapport.',
    lead: 'Vous parlez à l’agent racine. Ce qui se passe en dessous est l’affaire des agents, et Flottille en garde chaque étape en vue.',
    steps: [
      {
        step: 'Démarrer',
        surface: 'un message ou une spec prête',
        body: 'Écrivez à un agent dans un projet, ou lancez le développement d’une spec : dans le dossier du projet, ou dans un workspace avec sa branche dans chaque dépôt.',
      },
      {
        step: 'Répartir',
        surface: 'agent_launch',
        body: 'Le lead confie des tâches précises à des enfants, jusqu’à douze à la fois par projet, ou démarre pour vous une session entière dans un autre workspace, qu’il pilote.',
      },
      {
        step: 'Agir',
        surface: 'le contrôle',
        body: 'Chaque appel d’outil est classé. Les inoffensifs passent ; les autres vont à un petit modèle juge ou à vous, selon le mode de la session.',
      },
      {
        step: 'Rendre compte',
        surface: 'les livraisons',
        body: 'Le rapport d’un enfant, sa question, sa panne ou son silence arrive à son parent, enregistré avant d’être envoyé. Une session pilotée qui pose une question, rend compte ou se termine réveille son pilote.',
      },
      {
        step: 'Répondre',
        surface: 'Waiting for you',
        body: 'Ce qui a besoin de vous est au même endroit. Une session pilotée demande d’abord à son pilote, qui lui répond ou vous transmet ce que vous seul pouvez décider.',
      },
    ],
  },
  specs: {
    eyebrow: 'Du ticket à la spec',
    title: 'Un agent écrit la spec. Vous faites les choix.',
    lead: 'Specs part d’un ticket, ou d’une phrase. Un agent le lit, lit le code, ne vous demande que ce qui change le résultat, et écrit ce dont un développeur a besoin pour le construire sans deviner. Specs reste désactivé tant que vous ne l’activez pas dans les réglages.',
    steps: [
      {
        step: 'Demander',
        surface: 'Write the spec',
        body: 'Depuis la ligne d’un ticket, ou New spec à partir d’une idée. Les questions arrivent par vagues, chacune avec au moins deux options dont une recommandée, avec sa raison ; vous répondez d’un clic.',
      },
      {
        step: 'Écrire',
        surface: 'C1, D1',
        body: 'Le problème, le comportement attendu en phrases vérifiables (C1, C2…), chaque décision avec les options écartées (D1, D2…), et ce qui est hors du périmètre.',
      },
      {
        step: 'Prête',
        surface: 'votre geste',
        body: 'Ready et Draft ne sont qu’à vous, et Ready attend qu’aucune question ne reste ouverte. Une spec prête est verrouillée : plus aucun agent ne l’écrit.',
      },
      {
        step: 'Développer',
        surface: 'Launch development',
        body: 'Une session dans un nouveau workspace lié aux tickets, dont le premier message est la spec. In progress, Review et Done suivent cette session et sa pull request.',
      },
    ],
    points: [
      {
        label: 'Trois modes',
        body: 'Seule, sans ticket. Interne : le ticket est lu, jamais écrit. Ou le ticket est la spec : sa description est écrite à chaque Ready, et jamais par-dessus la modification de quelqu’un d’autre sans vous demander.',
      },
      {
        label: 'Amendée quand vous décidez',
        body: 'Un choix que vous faites pendant le développement revient à la spec comme un amendement, que vous acceptez ou refusez, marqué comme décidé pendant le développement, son ancien texte gardé.',
      },
      {
        label: 'Relue d’un œil neuf',
        body: '<code>/review</code>, ou l’ouverture de la pull request, lance une relecture : un pilote fait tourner des passes (la spec, les bugs, les standards du projet), puis un vérificateur, et livre à la session ce qui est confirmé. Rien n’est bloqué.',
      },
    ],
    footnote:
      'Désactivé par défaut. Activé une fois dans les réglages, Specs l’est dans tous les projets, sauf ceux où vous le désactivez ; la relecture s’active de la même façon.',
  },
  tree: {
    shotAlt:
      'La conversation du lead : ses deux sous-agents, l’un en plein tour, l’autre terminé avec son rapport ; la demande qu’il a faite ; le rapport reçu.',
    eyebrow: 'L’arbre',
    title: 'Les sous-agents sont de vrais agents, rattachés à leur parent pour toujours.',
    lead: 'Les enfants d’un agent ne sont pas des fils cachés en lui. Chacun est une session à part, avec son propre contexte, que vous pouvez ouvrir et lire. Flottille dit au parent tout ce qui compte, et le réveille quand quelque chose arrive, ou quand rien n’arrive.',
    points: [
      {
        label: 'Le parent est prévenu',
        body: 'Un rapport, une question, un appel retenu, une panne, ou cinq minutes sans signe d’activité : chacun arrive au parent aussitôt. Un enfant bloqué est remplacé une fois, et le parent le sait.',
      },
      {
        label: 'Des sessions qu’il démarre pour vous',
        body: 'L’agent à qui vous parlez peut démarrer une session entière, dans un autre workspace, que vous voyez et à qui vous parlez comme à la vôtre. Pilotée, il la suit et il est réveillé quand elle pose une question, rend compte ou se termine ; confiée, il vous la laisse.',
      },
      {
        label: 'Une seule façon de demander',
        body: '<code>ask</code>, et Flottille l’achemine : un enfant demande à son parent, une session pilotée à son pilote, toute autre racine à vous. Vous lisez chaque agent ; seul son parent écrit à un enfant.',
      },
      {
        label: 'Un arbre silencieux est quand même vérifié',
        body: 'Un lead dont les enfants tournent sans rien livrer depuis vingt minutes, par défaut, reçoit une ligne par enfant : ce qu’il exécute, depuis quand, ce qu’il attend. L’intervalle double tant que rien ne change.',
      },
      {
        label: 'Arrêter un parent arrête son arbre',
        body: 'Du plus profond au plus haut, pour qu’aucun orphelin ne continue dans un worktree. Une session pilotée continue quand son pilote s’arrête : elle vous revient.',
      },
    ],
    footnote:
      'Un enfant ne lance aucun agent : seule une racine a cet outil. Une session qu’un agent démarre pour vous est une racine, elle peut donc lancer des enfants ; une session qu’elle démarrerait à son tour vous est soumise.',
  },
  gate: {
    shotAlt:
      'Le rail de la session : l’arbre d’agents avec leur part de contexte, le workspace, et une demande qui vous attend, avec la raison du juge et celle des règles.',
    eyebrow: 'Le contrôle',
    title: 'Chaque appel d’un agent passe par un seul point de contrôle.',
    lead: 'Le contrôle dit de quel genre d’appel il s’agit ; le mode de la session dit qui y répond. Aucun appel n’attend un humain : l’agent reçoit une réponse tout de suite, et l’issue lui parvient plus tard.',
    points: [
      {
        label: 'Les appels inoffensifs passent',
        body: 'Lire dans le projet, écrire dans un workspace, une commande dont les règles savent qu’elle ne fait que lire, une tâche dans un workspace.',
      },
      {
        label: 'Ask, Auto ou Full',
        body: 'En Ask, le reste est une carte pour vous. En Auto, un petit modèle juge, sur votre propre quota, l’autorise ou vous le demande : il ne peut pas refuser. Full laisse passer le reste et l’enregistre, dessiné dans la couleur d’alarme ; quelques appels vous reviennent même là, comme mettre fin à une autre session ou arrêter un service.',
      },
      {
        label: 'Certains appels viennent toujours à vous',
        body: 'Un push forcé, réécrire un historique déjà sur un remote, un fichier <code>.env</code>, agir en tant qu’un autre utilisateur : une carte avec un avertissement fort, en Ask comme en Auto.',
      },
      {
        label: 'Jamais de shell',
        body: 'Les commandes tournent sans shell : la syntaxe shell est refusée, jamais contournée par des guillemets. Afficher un login est refusé dans tous les modes.',
      },
    ],
    footnote:
      'Ce n’est pas un bac à sable : un programme lancé par un agent agit avec vos droits, et le contrôle ne voit pas ce que ce programme touche.',
  },
  bare: {
    eyebrow: 'Mode bare',
    title: 'Un agent a les outils de Flottille, et rien d’autre.',
    lead: 'Flottille lance le programme d’agent que vous avez installé, avec ses propres outils, réglages, skills, plugins et serveurs MCP coupés. Ce qu’il peut faire tient dans cette liste : il n’a pas d’autre moyen de lancer une commande ou un agent.',
    points: [
      {
        label: 'Forges et tickets, par vos propres CLI',
        body: 'Les pull requests, leurs checks et leurs pipelines sur GitHub et Bitbucket, les tickets sur GitHub et Jira, par vos <code>gh</code>, <code>bkt</code> et <code>acli</code>. Chaque écriture est un appel à juger.',
      },
      {
        label: 'Votre connexion reste la vôtre',
        body: 'Flottille n’a pas de login à lui et ne lit jamais les identifiants d’un agent. Un secret gardé dans son coffre reste dans le trousseau de votre système, et les agents s’en servent sans jamais le voir. Les secrets trouvés dans des fichiers ou des sorties sont masqués avant d’être enregistrés ou affichés.',
      },
      {
        label: 'Le web, lu pour lui',
        body: '<code>web</code> lit une page ou cherche sur le web, jamais sur votre machine ni sur un réseau privé. Une page qu’on lui a montrée passe ; une adresse qu’il a construite est jugée, puisqu’elle envoie au dehors ce qu’elle contient.',
      },
      {
        label: 'Se réveiller plus tard, sans sonder',
        body: 'Un agent s’abonne aux checks, à la review ou à l’approbation d’une pull request, à un pipeline qu’il a lancé ou à un ticket, ou demande à être réveillé à une heure, et termine son tour. L’événement le réveille.',
      },
    ],
    mock: {
      title: 'Les outils d’un lead',
      subtitle: 'mode bare',
      missing: 'Ce qu’il n’a pas',
      missingItems: [
        'un shell',
        'les sous-agents de son fournisseur',
        'vos réglages',
        'vos skills et plugins',
        'vos serveurs MCP',
      ],
      childNote:
        'agent_*, session_* et fs_* valent pour leur famille ; forge, tickets et vault viennent quand le projet les a. Un enfant garde les fichiers, les exécutions et le web, puis report et ask.',
    },
  },
  workspaces: {
    shotAlt:
      'Une page projet : trois dépôts, le dossier principal et deux workspaces, chacun avec ses sessions et l’avance de chaque dépôt.',
    eyebrow: 'Workspaces',
    title: 'Un travail, une branche dans chaque dépôt.',
    lead: 'Un projet est un dossier : un dépôt, ou plusieurs côte à côte. Un workspace prend un worktree git de chacun, sur un même nom de branche, dans un même dossier, et le prépare avec les étapes du projet.',
    points: [
      {
        label: 'Fait pour plusieurs dépôts',
        body: 'Chacun avec sa règle de branche de base et son remote. Une étape peut tourner une fois par dépôt, dans l’ordre des dépendances.',
      },
      {
        label: 'Une préparation sans hooks shell',
        body: 'Copier les fichiers ignorés comme <code>.env</code>, lier des dossiers partagés, lancer <code>npm install</code> ; des variables injectées dans chaque commande à la place d’un <code>.envrc</code>.',
      },
      {
        label: 'Votre propre git',
        body: 'Flottille lance votre binaire <code>git</code>, sans shell. Les réglages du projet restent dans le dossier de Flottille : vos dépôts ne reçoivent que les worktrees de git et leurs branches.',
      },
      {
        label: 'Supprimer ne perd jamais de travail',
        body: 'Un worktree avec des fichiers non commités, ou des commits sur aucun remote, n’est pas supprimé : Flottille les nomme, et ne les jette que si votre réponse à sa carte le dit.',
      },
    ],
  },
  window: {
    eyebrow: 'La fenêtre',
    title: 'Une fenêtre native, calme tant que rien ne se passe.',
    lead: 'Les projets, leurs lieux et leurs sessions à gauche ; la conversation au milieu ; les agents, le workspace, les exécutions et ce qui vous attend à droite. Écrite en Rust avec GPUI : au repos, elle ne dessine rien.',
    points: [
      {
        label: 'Une seule marque par session',
        body: 'En cours, a besoin de vous, attend un minuteur ou une pull request : dit une fois, par la forme autant que par la couleur, et en mots sous le pointeur.',
      },
      {
        label: 'Des exécutions qu’on n’oublie pas',
        body: 'Chaque commande lancée par un agent ou par vous, avec sa sortie en direct et un Stop. Un projet avec un serveur qui tourne le montre dans l’arbre, et les services que partagent tous les projets, lancés une seule fois, ont leur propre page.',
      },
      {
        label: 'Tout ce qui bouge est animé',
        body: 'Court, en ease-out, interruptible, et le « reduced motion » du bureau respecté.',
      },
      {
        label: 'Ses propres couleurs, ou celles de votre thème',
        body: 'Tant que vous n’avez pas choisi, les couleurs de votre thème Omarchy, suivies en direct, s’il y en a un, et sinon la palette sombre de Flottille. Une palette claire existe aussi.',
      },
    ],
  },
  foundations: {
    eyebrow: 'Fondations',
    title: 'Un démon. Tous les clients lui parlent.',
    lead: 'Un démon possède les projets, les agents et leur arbre. La fenêtre est un client ; la ligne de commande, un serveur MCP local et vos propres scripts en sont d’autres.',
    items: [
      {
        title: 'Une ligne de commande pour tout',
        body: '<code>flottille</code>, ou <code>flot</code>, pilote tout, avec des sorties <code>--json</code> et un flux <code>watch</code> d’événements, un objet JSON par ligne.',
      },
      {
        title: 'Un accès pilote pour les agents extérieurs',
        body: '<code>flottille mcp</code> permet à un agent de code dans votre terminal de démarrer des agents racines, de leur écrire, et de lire l’état et la conversation de chaque agent.',
      },
      {
        title: 'Des événements qu’on reprend',
        body: 'Chaque changement est un événement numéroté et enregistré. Un client qui perd sa connexion reprend au dernier qu’il a vu.',
      },
      {
        title: 'Un seul stockage local',
        body: 'Conversations, appels d’outils, autorisations et livraisons dans un seul fichier SQLite, dans vos dossiers XDG.',
      },
      {
        title: 'Générique par principe',
        body: 'Rien de propre à une machine, un bureau, une forge ou un agent : des chemins XDG, des liens ouverts par votre système.',
      },
      {
        title: 'Une compaction que vous choisissez',
        body: 'Passé un seuil, à la fin d’un tour, un modèle que vous choisissez résume la conversation, et l’agent continue dans une nouvelle session avec ce résumé et ses derniers messages mot pour mot. Ou l’agent écrit lui-même sa passation.',
      },
    ],
  },
  next: {
    eyebrow: 'Ensuite',
    title: 'Après la 0.2.',
    lead: 'Ce que les jalons de Flottille prévoient ensuite, dans cet ordre, sans date.',
    items: [
      {
        label: '0.3',
        title: 'Des serveurs MCP externes, derrière le contrôle',
        body: 'Un serveur MCP déclaré une fois devient un outil pour chaque agent, sa version épinglée et chaque appel passé par le contrôle. D’abord agent-browser et agent-desktop.',
      },
      {
        label: 'Puis',
        title: 'Au-delà de cette machine',
        body: 'Un transport réseau, un client sur votre téléphone, et d’autres machines.',
      },
    ],
  },
  strip: {
    before: 'Gardez les agents que vous avez déjà installés et connectés. Flottille les pilote par',
    emphasis: 'ACP',
    after: 'et leur donne ses outils par MCP.',
    forgesLabel: 'Forges et tickets',
    forgesNote: 'par vos propres gh, bkt et acli',
  },
  install: {
    eyebrow: 'Installer',
    title: 'Installer Flottille.',
    lead: 'Une version stable est disponible pour Linux x86_64. Une bêta, plus avancée, est publiée à chaque fusion. Les deux s’installent dans ~/.local/bin, sans root.',
    stable: 'stable',
    beta: 'bêta',
    stableTab: 'Stable',
    betaTab: 'Bêta',
    program: {
      label: 'Installer',
      title: 'Le programme',
      body: 'Le démon, la ligne de commande, le serveur MCP et la fenêtre, dans un paquet pour Linux x86_64. Cette commande lance l’installeur de Flottille, qui vérifie la somme SHA-256 du paquet avant d’installer.',
      script: 'Voir le script',
      releases: 'Toutes les versions',
    },
    cards: [
      {
        label: 'Premiers pas',
        title: 'Vos agents, votre projet',
        body: 'Vérifiez quels programmes d’agent sont installés et connectés, enregistrez un dossier de projet, ouvrez la fenêtre.',
        command: 'flottille doctor\nflottille project add ~/app\nflottille window',
        cta: 'La ligne de commande',
        href: `${docsUrl}/cli.md`,
      },
      {
        label: 'Avancé',
        title: 'L’accès pilote',
        body: 'Laissez un agent de code qui tourne dans votre terminal piloter Flottille : son client MCP lance flottille mcp. Pour Claude Code, une fois :',
        command: 'claude mcp add --scope user flottille -- flottille mcp',
        cta: 'L’accès pilote (en anglais)',
        href: `${docsUrl}/cli.md#flottille-mcp`,
      },
    ],
    copy: 'Copier la commande',
    footnote:
      'Encore en chantier. Demande les programmes d’agent que vous utilisez, installés et connectés, et les bibliothèques avec lesquelles la fenêtre dessine : fontconfig, freetype, xkbcommon, wayland-client ou libxcb, un chargeur et un pilote Vulkan. La fenêtre et la documentation sont en anglais. AGPL-3.0-only.',
  },
  notFound: {
    meta: 'Page introuvable · Flottille',
    eyebrow: '404',
    title: 'Il n’y a pas de page à cette adresse.',
    lead: 'Elle est peut-être mal écrite, ou la page a changé de place. Tout sur Flottille est sur sa page d’accueil.',
    home: 'Retour à l’accueil',
    install: 'Installer Flottille',
  },
  footer: {
    tagline:
      'Flottille fait tourner des agents de code sur votre machine, et les garde tous en vue.',
    theme: 'Changer de thème',
    columns: [
      {
        title: 'Produit',
        links: [
          { label: 'La fenêtre', href: '#demo' },
          { label: 'Comment ça marche', href: '#loop' },
          { label: 'Du ticket à la spec', href: '#specs' },
          { label: 'Ensuite', href: '#next' },
          { label: 'Installer', href: '#install' },
        ],
      },
      {
        title: 'Idées',
        links: [
          { label: 'L’arbre', href: '#tree' },
          { label: 'Le contrôle', href: '#gate' },
          { label: 'Mode bare', href: '#bare' },
          { label: 'Workspaces', href: '#workspaces' },
        ],
      },
      {
        title: 'Ressources',
        links: [
          { label: 'Code source', href: repoUrl },
          { label: 'Design (en anglais)', href: `${docsUrl}/design.md` },
          { label: 'Ligne de commande', href: `${docsUrl}/cli.md` },
          { label: 'Versions', href: releasesUrl },
        ],
      },
    ],
    license: 'AGPL-3.0-only',
    status: 'Rust · ACP · MCP · GPUI. Linux d’abord. En chantier.',
  },
};
