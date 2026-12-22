const board = await selected();
await schematic(board);
await openDoc(board.pcb);
if (!await eda.pcb_Document.importChanges(board.sch, true)) throw new Error("PCB 导入原理图变更失败");
for (const {action} of __CLI__.args.positioning) {
  const matches = (await eda.pcb_PrimitiveComponent.getAll()).filter(c => c.getState_Designator() === action.reference);
  if (matches.length !== 1) throw new Error("无法唯一定位 PCB 位号 " + action.reference);
  const p = {x:action.x,y:action.y};
  if (action.rotation != null) p.rotation = action.rotation;
  if (!await eda.pcb_PrimitiveComponent.modify(matches[0].getState_PrimitiveId(),p)) throw new Error("PCB 器件移动失败");
}
if (__CLI__.args.routes.length) {
  const routed = await eda.pcb_Document.autoRouting({RoutingNets: __CLI__.args.routes, optimization: 1});
  if (!routed) throw new Error("局部布线无结果");
}
await eda.pcb_Document.save();
return true;
