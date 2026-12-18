// The lookup tables. The page sets globalThis.__SC_DATA__ before loading these modules
// (editor/web/boot-data.ts). In Bedrock Painter this copy only runs in the app window.
export interface CoreData { blocks: any; items: any; javaBlockEntities: any; upgradeSchemas: any }

const data = (globalThis as any).__SC_DATA__;
if (!data) throw new Error('the structure tables did not load');
export const DATA: CoreData = data;
