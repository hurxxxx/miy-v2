import { businessUploadRequest, request, type AppRuntime } from "../browser";

export function businessRuntime(csrf: string): Pick<AppRuntime, "business" | "businessUpload"> {
  return {
    business: (alias, operation, input) => {
      if (!/^[a-z][a-z0-9]{0,47}$/.test(alias) || !/^[a-z][a-z0-9_]{0,47}$/.test(operation)) throw new Error("invalid_import");
      return request("/__miy/connections/" + alias + "/api/business/" + operation, csrf, {
        method: "POST", body: JSON.stringify(input), headers: { "content-type": "application/json" },
      });
    },
    businessUpload: async (target, file, input) => {
      const { path, init } = await businessUploadRequest(target, file, input);
      return request("/__miy" + path, csrf, init);
    },
  };
}
