// dsh n'accepte pas d'en-tête libre : on ajoute ici ceux de la connexion, sur les seules demandes au modèle.
const { EVAL_BASE_URL, EVAL_HEADERS } = process.env;
const send = globalThis.fetch;
globalThis.fetch = (url, init) => {
  const request = new Request(url, init);
  if (!request.url.startsWith(EVAL_BASE_URL)) return send(request);
  for (const [name, value] of Object.entries(JSON.parse(EVAL_HEADERS))) request.headers.set(name, value);
  return send(request);
};
