"""Pilotage de la fenêtre Claude Desktop par UI Automation (un seul thread)."""
import re
import time


class Erreur(Exception):
    pass


class Boutons:
    def __init__(self, config, auto=None):
        if auto is None:
            import uiautomation as auto
        self.auto = auto
        self.config = config
        self.clavier = False  # dictée ouverte par Ctrl+D

    def fenetre(self):
        for f in self.auto.GetRootControl().GetChildren():
            if f.ClassName == "Chrome_WidgetWin_1" and re.search(self.config["fenetre"], f.Name or ""):
                return f
        raise Erreur("fenêtre Claude introuvable")

    def controles(self, type_):
        for c, _ in self.auto.WalkControl(self.fenetre(), maxDepth=60):
            if c.ControlTypeName == type_:
                yield c

    def chercher(self, *cles):
        """Pour chaque clé, le dernier bouton dont le nom correspond (motifs par priorité)."""
        boutons = [(b.Name or "", b) for b in self.controles("ButtonControl")]
        trouves = []
        for cle in cles:
            trouve = None
            for motif in self.config["boutons"][cle]:
                liste = [b for nom, b in boutons if re.search(motif, nom.strip(), re.I)]
                if liste:
                    trouve = liste[-1]
                    break
            trouves.append(trouve)
        return trouves

    def attendre(self, cle, secondes):
        fin = time.monotonic() + secondes
        while True:
            bouton = self.chercher(cle)[0]
            if bouton or time.monotonic() > fin:
                return bouton
            time.sleep(0.3)

    def presser(self, bouton):
        motif = bouton.GetInvokePattern()
        if not motif:
            raise Erreur("bouton sans action Invoke")
        motif.Invoke()

    def devant(self):
        f = self.fenetre()
        f.SetActive()
        time.sleep(0.2)
        au_premier_plan = self.auto.GetForegroundControl()
        if not au_premier_plan or au_premier_plan.NativeWindowHandle != f.NativeWindowHandle:
            raise Erreur("impossible de mettre Claude au premier plan")

    def ouvrir_dictee(self):
        fermer, ouvrir = self.chercher("fermer_dictee", "ouvrir_dictee")
        if fermer:
            return
        if ouvrir:
            self.presser(ouvrir)
            self.clavier = False
        else:
            self.devant()
            self.auto.SendKeys("{Ctrl}d")
            self.clavier = True
            if not self.attendre("fermer_dictee", 2):
                self.clavier = False
                raise Erreur("ni bouton de dictée ni effet de Ctrl+D")

    def fermer_dictee(self):
        fermer, ouvrir = self.chercher("fermer_dictee", "ouvrir_dictee")
        if fermer:
            self.presser(fermer)
        elif ouvrir:
            pass  # déjà fermée
        elif self.clavier:
            self.devant()
            self.auto.SendKeys("{Ctrl}d")
        else:
            raise Erreur("bouton de fin de dictée introuvable")
        self.clavier = False

    def champ(self):
        champs = list(self.controles("EditControl"))
        nommes = [c for c in champs
                  if any(re.search(m, (c.Name or "").strip(), re.I) for m in self.config["brouillon"])]
        if not (nommes or champs):
            raise Erreur("zone de saisie introuvable")
        return (nommes or champs)[-1]

    @staticmethod
    def texte(champ):
        motif = champ.GetPattern(10024)  # TextPattern
        if motif:
            return motif.DocumentRange.GetText(-1).strip()
        motif = champ.GetPattern(10002)  # ValuePattern
        if motif:
            return motif.Value.strip()
        raise Erreur("zone de saisie illisible")

    def lire_brouillon(self):
        return self.texte(self.champ())

    def vider_brouillon(self):
        champ = self.champ()
        avant = self.texte(champ)
        self.devant()
        champ.SetFocus()
        time.sleep(0.1)
        if not champ.HasKeyboardFocus:
            raise Erreur("zone de saisie sans le clavier")
        self.auto.SendKeys("{Ctrl}a{Delete}")
        time.sleep(0.3)
        if avant and self.texte(champ) == avant:
            raise Erreur("zone de saisie non vidée")

    def lire_reponse(self):
        bouton = self.attendre("lire", 5)
        if not bouton:
            raise Erreur("bouton de lecture introuvable")
        self.presser(bouton)
        if not self.attendre("arreter_lecture", 10):
            raise Erreur("lecture non détectée (pas de bouton d'arrêt)")

    def lecture_en_cours(self):
        return self.chercher("arreter_lecture")[0] is not None

    def couper_lecture(self):
        bouton = self.chercher("arreter_lecture")[0]
        if bouton:
            self.presser(bouton)

    def inspecter(self):
        for c, _ in self.auto.WalkControl(self.fenetre(), maxDepth=60):
            if c.ControlTypeName == "ButtonControl":
                print(f"{c.ControlTypeName} nom={c.Name!r} id={c.AutomationId!r}")
            elif c.ControlTypeName == "EditControl":  # jamais le texte saisi
                print(f"{c.ControlTypeName} id={c.AutomationId!r} classe={c.ClassName!r}")
