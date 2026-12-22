const board = await selected();
await openDoc(board.pcb);
const api = eda.pcb_ManufactureData;
const kind = __CLI__.args.kind;
const file = kind === "bom" ? await api.getBomFile("bom","csv")
  : kind === "gerber" ? await api.getGerberFile("gerber")
  : await api.getPickAndPlaceFile("pick-and-place","csv");
if (!file?.size) throw new Error("文件导出为空 " + kind);
const bytes = new Uint8Array(await file.arrayBuffer());
let binary = "";
for (let offset = 0; offset < bytes.length; offset += 8192) binary += String.fromCharCode(...bytes.subarray(offset, offset + 8192));
return {base64:btoa(binary)};
