type PacedQuery = { readonly id: "query" };
const paceMemory = new WeakMap<PacedQuery, "seen">();
export const forgetPace = (query: PacedQuery): void => {
  paceMemory.set(query, "seen");
};
