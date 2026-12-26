// `virtual:catalogue/<code>` is a language's catalogue with English filled in for every key it
// lacks, made at build time by `scripts/filled-catalogues.mjs` (step 4.6).
declare module "virtual:catalogue/*" {
  const catalogue: Record<string, string>;
  export default catalogue;
}
