async function openDoc(uuid) {
  const tab = await eda.dmt_EditorControl.openDocument(uuid);
  if (!tab || !(await eda.dmt_EditorControl.waitForDocumentReady(tab))) throw new Error("文档未就绪 " + uuid);
}
async function selected() {
  const deadline = Date.now() + 30000;
  let project;
  while (Date.now() < deadline) {
    project = await eda.dmt_Project.getCurrentProjectInfo();
    if (project && await eda.dmt_Project.waitForReady(project.uuid, 3000)) break;
    project = undefined;
    await new Promise(resolve => setTimeout(resolve, 400));
  }
  if (!project) throw new Error("等待目标工程加载超时");
  const pages = await eda.dmt_Schematic.getAllSchematicPagesInfo();
  const boards = await eda.dmt_Board.getAllBoardsInfo();
  const name = __CLI__.args.board;
  const matches = (boards || []).filter(b => !name || b.name === name);
  if (matches.length !== 1) throw new Error("请选择唯一关联原理图和 PCB 的板卡 " + JSON.stringify(boards));
  const board = matches[0];
  const id = x => typeof x === "string" ? x : x && x.uuid;
  const sch = id(board.schematic) || board.schematicUuid;
  const pcb = id(board.pcb) || board.pcbUuid;
  if (!sch || !pcb) throw new Error("无法解析板卡文档 " + JSON.stringify(board));
  return { sch, pcb, pages: (pages || []).filter(p => p.parentSchematicUuid === sch) };
}
async function schematic(board) {
  if (!board.pages.length) throw new Error("当前板卡没有原理图");
  for (const page of board.pages) await openDoc(page.uuid);
  const settled = await eda.sch_Document.waitForAllDocsConsistent();
  if (!settled || !settled.ok) throw new Error("原理图尚未同步 " + JSON.stringify(settled));
}
function pick(item, fields) {
  return Object.fromEntries(fields.map(f => [f, typeof item["getState_" + f] === "function" ? item["getState_" + f]() : null]));
}
