// English is the source language; the register tells which language to use
// through <html lang>.
const DUTCH = {
  "connecting...": "verbinden...",
  "This phone is not paired yet.": "Deze telefoon is nog niet gekoppeld.",
  "On the register, go to": "Ga op de kassa-pc naar",
  "Settings → Advanced → Mobile app": "Instellingen → Geavanceerd → Mobiele app",
  "and scan the QR code again.": "en scan de QR-code opnieuw.",
  "Flashlight": "Zaklamp",
  "Or type a barcode": "Of typ een barcode in",
  "Search": "Zoeken",
  "Add manually (without barcode)": "Handmatig toevoegen (zonder barcode)",
  "No active session": "Geen actieve sessie",
  "Name for this session": "Naam voor deze sessie",
  "Find old sessions": "Oude sessies opzoeken",
  "Search session by name": "Zoek sessie op naam",
  "Back to scanning": "Terug naar scannen",
  "Price (€)": "Prijs (€)",
  "VAT %": "BTW %",
  "Category": "Categorie",
  "Supplier": "Leverancier",
  "Track stock": "Voorraad bijhouden",
  "Warn at stock ≤": "Waarschuwen bij voorraad ≤",
  "Scan or type barcode": "Scan of typ barcode",
  "Generate": "Genereer",
  "e.g. 5": "bijv. 5",
  "Cancel": "Annuleren",
  "Edit": "Bewerken",
  "Save": "Opslaan",
  "New product": "Nieuw product",
  "Price": "Prijs",
  "VAT": "BTW",
  "Stock": "Voorraad",
  "Name": "Naam",
  "None": "Geen",
  "Start session": "Sessie starten",
  "Resume session": "Sessie hervatten",
  "Pause session": "Sessie pauzeren",
  "Stop session": "Sessie stoppen",
  "Server error": "Serverfout",
  "connected": "verbonden",
  "not connected": "niet verbonden",
  "The scanner could not be loaded, use the input field above.": "De scanner kon niet geladen worden, gebruik het invoerveld hierboven.",
  "Camera not available: this connection is not secure (https). Open the page again with the QR code and accept the certificate warning.": "Camera niet beschikbaar: deze verbinding is niet veilig (https). Open de pagina opnieuw via de QR-code en accepteer de certificaatwaarschuwing.",
  "Starting camera...": "Camera starten...",
  "No camera access, use the input field above.": "Geen cameratoegang, gebruik het invoerveld hierboven.",
  "Searching for": "Zoeken naar",
  "active": "actief",
  "paused": "gepauzeerd",
  "stopped": "gestopt",
  "Session": "Sessie",
  "Confirm name": "Bevestig naam",
  "Loading...": "Laden...",
  "No sessions found": "Geen sessies gevonden",
  "product": "product",
  "products": "producten",
  "Open": "Openen",
  "Delete": "Verwijderen",
  "Delete this session? Its list of products is lost, the products themselves are kept.": "Deze sessie verwijderen? De lijst met producten gaat verloren, de producten zelf blijven bestaan.",
  "This cannot be undone. Are you sure?": "Dit kan niet ongedaan worden gemaakt. Weet je het zeker?",
  "No category": "Geen categorie",
  "Not tracked": "Niet bijgehouden",
  "Edit product": "Product bewerken",
  "Enter a name": "Vul een naam in"
};

function t(text) {
  return document.documentElement.lang === 'nl' && DUTCH[text] ? DUTCH[text] : text;
}

function translatePage() {
  const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  while (walker.nextNode()) {
    const node = walker.currentNode;
    const text = node.nodeValue.trim();
    if (text) node.nodeValue = node.nodeValue.replace(text, () => t(text));
  }
  document.querySelectorAll('[placeholder]').forEach(el => { el.placeholder = t(el.placeholder); });
  document.querySelectorAll('[title]').forEach(el => { el.title = t(el.title); });
}
