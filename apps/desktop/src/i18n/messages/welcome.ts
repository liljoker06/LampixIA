import { defineMessages } from "../define";

/** The first-launch screen: what may go online, and where the models go. */
export default defineMessages({
  en: {
    title: "Before you start",
    intro:
      "Djinio runs on your computer. Nothing goes online on its own until you choose: here is what can connect, and where your models will go.",
    onlineTitle: "What may connect",
    updates: "Check for Djinio updates",
    updatesHint:
      "Asks github.com for the latest version number, a few seconds after start then every 6 hours. Nothing about you or your models is sent.",
    web: "Let the model search the web",
    webHint:
      "Only for the messages sent with 🌐 on: searches go to Mwmbl, Wikipedia and DuckDuckGo (or your SearXNG), and the pages the model reads are fetched from their sites.",
    onDemand:
      "Everything else connects only when you ask: the model hub (Hugging Face), installing a runtime, downloading a model.",
    on: "On",
    off: "Off",
    storageTitle: "Where the models go",
    storageHint: "A model takes from 1 to more than 30 GB: pick the drive with room to spare.",
    mostRoom: "most room",
    current: "now",
    otherFolder: "Other folder…",
    chosenFolder: "Chosen folder",
    willMove: "Your current models ({size}) will be moved there.",
    privacy: "Privacy policy",
    later: "You can change all of this later in Settings.",
    start: "Start",
  },
  fr: {
    title: "Avant de commencer",
    intro:
      "Djinio fonctionne sur votre ordinateur. Rien ne se connecte de lui-même avant votre choix : voici ce qui peut se connecter, et où iront vos modèles.",
    onlineTitle: "Ce qui peut se connecter",
    updates: "Vérifier les mises à jour de Djinio",
    updatesHint:
      "Demande à github.com le numéro de la dernière version, quelques secondes après le démarrage puis toutes les 6 heures. Rien sur vous ni sur vos modèles n'est envoyé.",
    web: "Laisser le modèle chercher sur le web",
    webHint:
      "Seulement pour les messages envoyés avec 🌐 activé : les recherches vont à Mwmbl, Wikipédia et DuckDuckGo (ou à votre SearXNG), et les pages que le modèle lit sont chargées depuis leurs sites.",
    onDemand:
      "Tout le reste ne se connecte que quand vous le demandez : le hub de modèles (Hugging Face), l'installation d'un moteur, le téléchargement d'un modèle.",
    on: "Oui",
    off: "Non",
    storageTitle: "Où ranger les modèles",
    storageHint: "Un modèle pèse de 1 à plus de 30 Go : choisissez le disque qui a de la place.",
    mostRoom: "le plus de place",
    current: "actuel",
    otherFolder: "Autre dossier…",
    chosenFolder: "Dossier choisi",
    willMove: "Vos modèles actuels ({size}) y seront déplacés.",
    privacy: "Politique de confidentialité",
    later: "Vous pourrez tout changer plus tard dans les Paramètres.",
    start: "Commencer",
  },
  es: {
    title: "Antes de empezar",
    intro:
      "Djinio funciona en tu ordenador. Nada se conecta por sí solo hasta que elijas: esto es lo que puede conectarse, y dónde irán tus modelos.",
    onlineTitle: "Lo que puede conectarse",
    updates: "Buscar actualizaciones de Djinio",
    updatesHint:
      "Pregunta a github.com el número de la última versión, unos segundos después de arrancar y luego cada 6 horas. No se envía nada sobre ti ni sobre tus modelos.",
    web: "Dejar que el modelo busque en la web",
    webHint:
      "Solo en los mensajes enviados con 🌐 activado: las búsquedas van a Mwmbl, Wikipedia y DuckDuckGo (o a tu SearXNG), y las páginas que lee el modelo se cargan desde sus sitios.",
    onDemand:
      "Todo lo demás solo se conecta cuando lo pides: el hub de modelos (Hugging Face), instalar un motor, descargar un modelo.",
    on: "Sí",
    off: "No",
    storageTitle: "Dónde guardar los modelos",
    storageHint: "Un modelo ocupa de 1 a más de 30 GB: elige el disco con espacio de sobra.",
    mostRoom: "más espacio",
    current: "actual",
    otherFolder: "Otra carpeta…",
    chosenFolder: "Carpeta elegida",
    willMove: "Tus modelos actuales ({size}) se moverán allí.",
    privacy: "Política de privacidad",
    later: "Podrás cambiar todo esto más tarde en Ajustes.",
    start: "Empezar",
  },
});
