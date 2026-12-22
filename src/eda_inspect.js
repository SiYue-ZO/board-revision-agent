const board = await selected();
await schematic(board);
const netlist = await eda.sch_ManufactureData.getNetlistFile("netlist", "JLCEDA");
if (!netlist || !netlist.size) throw new Error("网表导出为空");
const raw = await netlist.text();
const pages = [];
for (const page of board.pages) {
  await openDoc(page.uuid);
  pages.push({
    name: page.name, uuid: page.uuid,
    parts: (await eda.sch_PrimitiveComponent.getAll()).map(c => pick(c, ["PrimitiveId","Designator","Name","ManufacturerId","SupplierId","X","Y"])),
    wires: (await eda.sch_PrimitiveWire.getAll()).map(w => pick(w, ["PrimitiveId","Net","Line"]))
  });
}
await openDoc(board.pcb);
const common = ["PrimitiveId","Net","Layer","X","Y","StartX","StartY","EndX","EndY","LineWidth","Lines","Points","Polygon","PadNumber","Number","Designator","Rotation","Width","Height","Diameter","HoleDiameter","Footprint"];
const serialize = async (group) => typeof group?.getAll === "function" ? (await group.getAll()).map(o => pick(o, common)) : [];
const pcb = {};
for (const [key, group] of Object.entries({components:eda.pcb_PrimitiveComponent,pads:eda.pcb_PrimitivePad,lines:eda.pcb_PrimitiveLine,
 vias:eda.pcb_PrimitiveVia,outlines:eda.pcb_PrimitivePolyline,pours:eda.pcb_PrimitivePour,regions:eda.pcb_PrimitiveRegion})) {
  pcb[key] = await serialize(group);
}
const drc = await eda.pcb_Drc.check(true, false, false);
return { netlist: raw, pages, pcb, drc: typeof drc === "boolean" ? drc : null };
