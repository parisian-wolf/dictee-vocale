// « envoyer » dit à la fin du brouillon (3 fois au plus), avec la ponctuation de la dictée.
// Ni « renvoyer » ni « l'envoyer » ne comptent.
const COMMANDE =
  /(?:(?<![\p{L}\p{N}_'’-])envoy(?:er|ez|ées|ée|é)(?![\p{L}\p{N}_])[\s,.;:!?…-]*){1,3}$/iu

/** Le brouillon sans la commande finale, ou null s'il ne finit pas par elle. */
export function enlever(brouillon: string): string | null {
  const texte = brouillon.normalize('NFC')
  const trouve = COMMANDE.exec(texte)

  return trouve ? texte.slice(0, trouve.index).replace(/[\s,;:-]+$/, '') : null
}
