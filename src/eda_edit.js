const {page, action} = __CLI__.args;
await openDoc(page);
const wires = eda.sch_PrimitiveWire;
let result;
if (action.kind === "wire") {
  const line = action.points.flat();
  result = action.wire_id
    ? await wires.modify(action.wire_id, {line, ...(action.net ? {net: action.net} : {})})
    : await wires.create(line, action.net || undefined);
} else if (action.kind === "remove_wire") {
  if (!await wires.get(action.wire_id)) throw new Error("导线不存在 " + action.wire_id);
  result = await wires.delete(action.wire_id);
} else if (action.kind === "replace_part") {
  const matches = (await eda.sch_PrimitiveComponent.getAll()).filter(c => c.getState_Designator() === action.reference);
  if (matches.length !== 1) throw new Error("位号不唯一或器件不存在 " + action.reference);
  const current = matches[0];
  const device = await eda.lib_Device.get(action.device_uuid, action.library_uuid);
  if (!device) throw new Error("无法读取目标库器件");
  const old = pick(current, ["PrimitiveId","X","Y","Rotation","Mirror","AddIntoBom","AddIntoPcb","SubPartName"]);
  const replacement = await eda.sch_PrimitiveComponent.create(
    device, old.X, old.Y, old.SubPartName || undefined, old.Rotation, old.Mirror, old.AddIntoBom, old.AddIntoPcb);
  if (!replacement) throw new Error("替换器件放置失败");
  if (!await eda.sch_PrimitiveComponent.delete(old.PrimitiveId)) throw new Error("旧器件删除失败");
  result = await eda.sch_PrimitiveComponent.modify(replacement.getState_PrimitiveId(), {designator: action.reference});
} else {
  throw new Error("未知原理图操作");
}
if (!result) throw new Error("原理图操作未成功");
await eda.sch_Document.save();
const settled = await eda.sch_Document.waitForAllDocsConsistent();
if (!settled?.ok) throw new Error("原理图尚未同步");
return true;
