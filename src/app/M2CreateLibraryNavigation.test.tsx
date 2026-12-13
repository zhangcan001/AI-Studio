// @vitest-environment jsdom
import {cleanup,render,screen} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {readFileSync} from 'node:fs';
import {AppShellV3} from './v3/AppShellV3';
import {projectDisplayName} from '../i18n/statusLabels';
import {desktopDraftPublisher,leavesStoryboardWithDrafts,preservesCreateDraftForSettings} from './App';
import {useStudioStore} from '../stores/studioStore';
afterEach(cleanup);
it('guards row drafts on Library/project navigation even when the separate Create draft can be preserved',()=>{
 const route={kind:'create',projectId:'p',stage:'video'} as const;
 useStudioStore.setState({storyboardPrompts:{[JSON.stringify(['p','s','recipe'])]:''},storyboardFields:{}});
 try {
   expect(leavesStoryboardWithDrafts(route,{kind:'library',projectId:'p'})).toBe(true);
   expect(leavesStoryboardWithDrafts(route,{kind:'create',projectId:'other',stage:'video'})).toBe(true);
   expect(leavesStoryboardWithDrafts(route,{...route,shotId:'s'})).toBe(false);
   expect(leavesStoryboardWithDrafts({...route,projectId:'other'},{kind:'library',projectId:'other'})).toBe(false);
 } finally {useStudioStore.setState({storyboardPrompts:{},storyboardFields:{}});}
});
it('M2-2 preserves only owned Create to Library draft navigation',()=>{
 const route={kind:'create',projectId:'p',shotId:'s',stage:'video'} as const;
 expect(preservesCreateDraftForSettings(route,{kind:'library',projectId:'p',filter:'prompts'},'p:s:video')).toBe(true);
 expect(preservesCreateDraftForSettings(route,{kind:'library',projectId:'other'},'p:s:video')).toBe(false);
 expect(preservesCreateDraftForSettings(route,{kind:'library',projectId:'p'},undefined)).toBe(false);
});
it.each([['prj_default','Default Project','默认项目'],['prj_owned','My Film','My Film']])('M2-2 Shell displays %s through the existing name helper',(id,name,label)=>{
 render(<AppShellV3 route={{kind:'project',projectId:id,page:'overview'}} projectName={projectDisplayName(id,name)} navigate={vi.fn()} back={vi.fn()} projectSelector={<select aria-label="当前项目"><option>{label}</option></select>}><p>owned</p></AppShellV3>);
 expect(screen.getAllByText(label).length).toBeGreaterThan(0);
 expect(readFileSync('src/app/App.tsx','utf8')).toContain('projectName={activeProject ? projectDisplayName(activeProject.id, activeProject.name) : undefined}');
});

it("A2 · sends changes immediately and coalesces rapid edits behind an in-flight close flag", async () => {
  let complete!: () => void;
  const send = vi.fn((_dirty: boolean) => new Promise<void>(resolve => { complete = resolve; }));
  const publish = desktopDraftPublisher(send);
  publish(true);
  expect(send.mock.calls).toEqual([[true]]);
  publish(false);
  publish(true);
  publish(false);
  expect(send.mock.calls).toHaveLength(1);
  complete();
  await vi.waitFor(() => expect(send.mock.calls).toEqual([[true], [false]]));
  publish(true);
  complete();
  await vi.waitFor(() => expect(send.mock.calls).toEqual([[true], [false], [true]]));
  complete();
});
