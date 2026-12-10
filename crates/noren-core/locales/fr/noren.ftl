# Le texte de noren montré aux utilisateurs (NORE-486). Les clés de configuration, noms de
# modules et de CSS, l'aide de la CLI et les journaux restent en anglais.

## Autorisations (docs/permissions.md)

perm-accessibility = Accessibilité
perm-screen-recording = Enregistrement de l'écran
perm-system-audio = Enregistrement de l'audio du système
perm-location = Localisation
perm-bluetooth = Bluetooth

pane-accessibility = Confidentialité et sécurité → Accessibilité
pane-screen-recording = Confidentialité et sécurité → Enregistrement de l'écran et de l'audio du système
pane-location = Confidentialité et sécurité → Service de localisation
pane-bluetooth = Confidentialité et sécurité → Bluetooth

permission-hint = noren a besoin de l'autorisation { $permission } : Réglages Système → { $pane } (`noren permissions open { $name }`)

why-tray-list = lister et ouvrir les éléments de la barre des menus
why-tray-icons = dessiner leurs icônes (leurs noms sinon)
why-window-title = le titre de la fenêtre active (le nom de l'app sinon)
why-wifi = le nom du réseau Wi-Fi (`essid-fallback`, ou `essid-map`, sinon)
why-bluetooth = l'état du Bluetooth et ses appareils
why-upower = la batterie des périphériques Bluetooth (les appareils Magic s'affichent sans)
why-cava = le spectre de ce qui est lu

state-granted = accordée
state-denied = refusée
state-not-asked = pas encore demandée (macOS la demande quand un module en a besoin)
state-needs-bundle = seule Noren.app peut l'obtenir (lancez l'app, ou scripts/bundle.sh)
state-unknown = impossible à vérifier ; macOS la demande au démarrage du module

report-line = { $permission } : { $state }
report-unused = { $permission } : { $state } (aucun module configuré ne s'en sert)
report-fix = à faire : Réglages Système → { $pane } (`noren permissions open { $name }`)

## Barre des menus

tray-no-permission = Barre des menus : { $hint }. Cliquez pour l'ouvrir.
tray-chooser = Choisir les éléments de la barre des menus affichés ici

## Barre

bar-accessibility-label = barre noren { $id }
