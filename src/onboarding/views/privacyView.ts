// Step 1: privacy disclosure required by the design before any capture.

import { button, element } from "../dom";
import { stepFooter, type StepContext, type StepView } from "./stepView";

/** Each disclosed fact, in reading order. */
const PRIVACY_POINTS: readonly string[] = [
  "Quand tu appuies sur le raccourci, le texte sélectionné et la phrase qui l'entoure (environ 500 caractères au maximum) sont envoyés au fournisseur IA configuré pour rédiger la définition.",
  "Rien n'est capturé dans les champs de mot de passe ni dans les apps exclues (gestionnaires de mots de passe comme 1Password, Bitwarden ou le Trousseau d'accès).",
  "Le journal d'usage reste sur cet ordinateur et ne contient ni le terme ni son contexte : seulement la date, l'app, la longueur du terme, la présence de contexte, le délai d'affichage, ta note 👍/👎 et la durée d'ouverture de la bulle. Il est conservé 30 jours ; tu peux l'exporter ou l'effacer depuis l'icône cursordef.",
  "Ta clé API est rangée dans le trousseau du système, jamais dans un fichier ni dans le journal.",
];

/** Renders the disclosure list and the acknowledgement button. */
export function renderPrivacyStep(context: StepContext): StepView {
  const intro = element("p", {
    text: "cursordef définit un terme tel qu'il est utilisé dans ce que tu lis. Voici exactement ce qui quitte ton ordinateur :",
  });
  const list = element(
    "ul",
    { className: "points" },
    PRIVACY_POINTS.map((point) => element("li", { text: point })),
  );
  const footer = stepFooter(context, [button("J'ai compris", context.goNext)]);
  return { root: element("section", { className: "step" }, [intro, list, footer]) };
}
