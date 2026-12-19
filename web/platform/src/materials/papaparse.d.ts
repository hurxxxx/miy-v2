declare module "papaparse" {
  const Papa: {
    parse(input: string, options: { delimiter: string; skipEmptyLines: boolean }): { data: string[][] };
  };
  export default Papa;
}
