import { assetBuildId, protocolVersion, type AppSnapshot, type BridgeEvent, type BridgeRequest, type BridgeResponse } from '../../contracts/app'
import type { Transport } from './Transport'
import type { ModuleSnapshot, ModuleSnapshotItem } from '../../contracts/modules'
import type { EffectiveLanguageCode, LanguageCode } from '../../contracts/settings'
import { validUpdateInterval, type UpdateCheckPreferences } from '../../contracts/settings'
import { projectRepositoryUrl } from '../../contracts/project'
import { safeDescriptionUrl } from '../../modules/description'
export class MockTransport implements Transport {
  readonly mode='Mock' as const; private readonly listeners=new Set<(event:BridgeEvent)=>void>(); private disposed=false
  private nonce:string|null=null;private sessionToken:string|null=null;private phase:'PreReady'|'ChallengeIssued'|'Activated'='PreReady'
  private showLogsInSidebar=true
  private configuredLanguageCode:LanguageCode='system'
  private effectiveLanguageCode:EffectiveLanguageCode='en-US'
  private appearancePresetId='qing-default'
  private themeMode:'system'|'light'|'dark'='system'
  private fontId='Default'
  private readonly fonts=[
    {id:'Default',source:'default' as const,displayName:'Default',familyName:null,resourceUrl:null},
    {id:'system:Segoe UI',source:'system' as const,displayName:'Segoe UI',familyName:'Segoe UI',resourceUrl:null},
    {id:'system:Consolas',source:'system' as const,displayName:'Consolas',familyName:'Consolas',resourceUrl:null},
  ]
  private mainWindowCloseBehavior:'Ask'|'MinimizeToNotificationArea'|'ExitApplication'='MinimizeToNotificationArea'
  private windowWidth=1100
  private windowHeight=720
  private startupFullscreen=false
  private updatePreferences: UpdateCheckPreferences = { checkHostUpdatesOnStartup: true, checkModuleUpdatesOnStartup: true, hostUpdateIntervalMinutes: 360, moduleUpdateIntervalMinutes: 60 }
  private startupPresentationMode:'MainWindow'|'Minimized'|'FloatingBadge'='FloatingBadge'
  private launchAtLogin=false
  canConfigureLaunchAtLogin=true
  canRepairStartup=true
  private modules:ModuleSnapshotItem[]=[
    {id:'qing.hello',displayName:'Hello Module',displayDescription:'A small example module for validating the Qing workspace.',version:'0.1.0',author:'QingMo-A',runtimeType:'InProcess',loadMode:'Manual',runtimeState:'NotLoaded',isValid:true,errorCount:0,errors:[],permissions:[],minimumHostVersion:'0.2.0-alpha',isUserInstalled:false,canRemove:false,canLoad:true,canActivate:false,canOpen:false,canDeactivate:false,canUnload:false,isBusy:false,isExecutionBlocked:false,isStartupEnabled:false,startupAuthorizationState:'NotEnabled',canChangeStartupAuthorization:true,isStartupAuthorizationBusy:false,updateStatus:'NotChecked',targetVersion:null,releaseNotes:null,isFromStaleCache:false,canCheckForUpdate:true,isUpdateCheckBusy:false,canDownloadUpdate:false,downloadStatus:'NotDownloaded',isDownloadActive:false,downloadBytesReceived:0,downloadExpectedBytes:0,canInstallVerifiedUpdate:false},
    {id:'qing.texttools',displayName:'Text Tools',displayDescription:'Lightweight text conversion and formatting tools.',version:'0.1.0',author:'QingMo-A',runtimeType:'OutOfProcess',loadMode:'Manual',runtimeState:'Running',isValid:true,errorCount:0,errors:[],permissions:['Clipboard'],minimumHostVersion:'0.2.0-alpha',isUserInstalled:true,canRemove:true,canLoad:false,canActivate:false,canOpen:true,canDeactivate:true,canUnload:true,isBusy:false,isExecutionBlocked:false,isStartupEnabled:true,startupAuthorizationState:'Enabled',canChangeStartupAuthorization:true,isStartupAuthorizationBusy:false,updateStatus:'UpdateAvailable',targetVersion:'0.2.0',releaseNotes:'Improves text conversion and reliability.',isFromStaleCache:false,canCheckForUpdate:true,isUpdateCheckBusy:false,canDownloadUpdate:true,downloadStatus:'NotDownloaded',isDownloadActive:false,downloadBytesReceived:0,downloadExpectedBytes:131072,canInstallVerifiedUpdate:false}
  ]
  async request(message:BridgeRequest):Promise<BridgeResponse>{
    if(this.disposed)throw new Error('Bridge transport is disposed.')
    if(message.protocolVersion!==protocolVersion)return this.error(message,'ProtocolMismatch')
    const snapshot:AppSnapshot={environmentKind:'Mock',environmentDisplayName:'Browser Mock Environment',hostVersion:'mock',deviceName:'Browser preview',apiVersion:1,protocolVersion,totalModuleCount:4,validModuleCount:3,runningModuleCount:1,generatedAt:new Date().toISOString()}
    if(message.command==='web.ready'){
      if(this.phase!=='PreReady')return this.error(message,'InvalidBridgePhase')
      this.nonce=this.randomToken();this.phase='ChallengeIssued';return this.ok(message,{activationNonce:this.nonce,snapshot})
    }
    if(message.command==='app.ping'){
      const activation=typeof message.payload.activationNonce==='string';const session=typeof message.payload.sessionToken==='string'
      if(activation===session)return this.error(message,'InvalidPingCredential')
      if(activation){if(this.phase!=='ChallengeIssued'||message.payload.activationNonce!==this.nonce)return this.error(message,'InvalidActivationNonce');this.nonce=null;this.sessionToken=this.randomToken();this.phase='Activated';return this.ok(message,{pong:true,hostTime:new Date().toISOString(),sessionToken:this.sessionToken,activated:true})}
      if(this.phase!=='Activated')return this.error(message,'BridgeNotActivated')
      if(message.payload.sessionToken!==this.sessionToken)return this.error(message,'InvalidSessionToken')
      return this.ok(message,{pong:true,hostTime:new Date().toISOString(),activated:true})
    }
    if(message.command==='app.getSnapshot'){if(this.phase!=='Activated')return this.error(message,'BridgeNotActivated');return this.ok(message,snapshot)}
    if(message.command==='app.openRepository'){if(this.phase!=='Activated')return this.error(message,'BridgeNotActivated');if(Object.keys(message.payload).length)return this.error(message,'InvalidPayload');window.open(projectRepositoryUrl,'_blank','noopener,noreferrer');return this.ok(message,{opened:true})}
    if(message.command==='app.openExternalUrl'){if(this.phase!=='Activated')return this.error(message,'BridgeNotActivated');const url=safeDescriptionUrl(message.payload.url);if(!url||Object.keys(message.payload).length!==1)return this.error(message,'externalLinkInvalid');window.open(url,'_blank','noopener,noreferrer');return this.ok(message,{opened:true})}
    if(message.command==='modules.getSnapshot'){if(this.phase!=='Activated')return this.error(message,'BridgeNotActivated');if(Object.keys(message.payload).length)return this.error(message,'InvalidPayload');return this.ok(message,this.moduleSnapshot())}
    if(message.command==='modules.import'){if(this.phase!=='Activated')return this.error(message,'BridgeNotActivated');if(Object.keys(message.payload).length)return this.error(message,'InvalidPayload');return this.ok(message,{disposition:'Cancelled',importedModuleId:null,snapshot:this.moduleSnapshot()})}
    if(message.command==='modules.openDirectory'||message.command==='modules.remove'){
      if(this.phase!=='Activated')return this.error(message,'BridgeNotActivated')
      if(Object.keys(message.payload).length!==1||typeof message.payload.moduleId!=='string'||!message.payload.moduleId.trim())return this.error(message,'InvalidPayload')
      const index=this.modules.findIndex(item=>item.id===message.payload.moduleId);if(index<0)return this.error(message,'ModuleNotFound')
      const item=this.modules[index];if(item.isBusy)return this.error(message,'ModuleBusy');if(item.isExecutionBlocked)return this.error(message,'ModuleExecutionBlocked')
      if(message.command==='modules.remove'){if(!item.canRemove)return this.error(message,'ModuleOperationUnavailable');this.modules.splice(index,1)}
      return this.ok(message,{disposition:'Succeeded',snapshot:this.moduleSnapshot()})
    }
    if(message.command==='modules.setUpdateCheck'){
      if(this.phase!=='Activated')return this.error(message,'BridgeNotActivated')
      const index=this.modules.findIndex(item=>item.id===message.payload.moduleId)
      if(index<0||typeof message.payload.enabled!=='boolean'||Object.keys(message.payload).length!==2)return this.error(message,'InvalidPayload')
      this.modules[index]={...this.modules[index]!,isUpdateCheckEnabled:message.payload.enabled}
      return this.ok(message,this.moduleSnapshot())
    }
    if(message.command==='modules.checkUpdate'||message.command==='modules.downloadUpdate'){
      if(this.phase!=='Activated')return this.error(message,'BridgeNotActivated')
      if(Object.keys(message.payload).length!==1||typeof message.payload.moduleId!=='string'||!message.payload.moduleId.trim())return this.error(message,'InvalidPayload')
      const index=this.modules.findIndex(item=>item.id===message.payload.moduleId);if(index<0)return this.error(message,'ModuleNotFound')
      const item=this.modules[index];if(item.isBusy||item.isDownloadActive||item.isUpdateCheckBusy)return this.error(message,'ModuleBusy')
      if(message.command==='modules.checkUpdate')this.modules[index]={...item,updateStatus:item.id==='qing.texttools'?'UpdateAvailable':'UpToDate',targetVersion:item.id==='qing.texttools'?'0.2.0':null,releaseNotes:item.id==='qing.texttools'?'Improves text conversion and reliability.':null,canDownloadUpdate:item.id==='qing.texttools'}
      else{if(!item.canDownloadUpdate)return this.error(message,'ModuleUpdateUnavailable');this.modules[index]={...item,downloadStatus:'Verified',isDownloadActive:false,downloadBytesReceived:item.downloadExpectedBytes,canDownloadUpdate:false,canInstallVerifiedUpdate:true}}
      return this.ok(message,this.moduleSnapshot())
    }
    if(message.command==='modules.installVerifiedUpdate'){
      if(this.phase!=='Activated')return this.error(message,'BridgeNotActivated')
      if(Object.keys(message.payload).length!==1||typeof message.payload.moduleId!=='string'||!message.payload.moduleId.trim())return this.error(message,'InvalidPayload')
      const index=this.modules.findIndex(item=>item.id===message.payload.moduleId);if(index<0)return this.error(message,'ModuleNotFound')
      const item=this.modules[index];if(!item.canInstallVerifiedUpdate)return this.error(message,'ModuleUpdateUnavailable')
      const targetVersion=item.targetVersion!;this.modules[index]={...item,version:targetVersion,updateStatus:'NotChecked',targetVersion:null,releaseNotes:null,downloadStatus:'NotDownloaded',downloadBytesReceived:0,downloadExpectedBytes:0,canInstallVerifiedUpdate:false}
      return this.ok(message,{disposition:'Installed',sourceVersion:item.version,targetVersion,snapshot:this.moduleSnapshot()})
    }
    if(message.command==='modules.load'||message.command==='modules.activate'||message.command==='modules.open'||message.command==='modules.deactivate'||message.command==='modules.unload'){
      if(this.phase!=='Activated')return this.error(message,'BridgeNotActivated')
      if(Object.keys(message.payload).length!==1||typeof message.payload.moduleId!=='string'||!message.payload.moduleId.trim())return this.error(message,'InvalidPayload')
      const index=this.modules.findIndex(item=>item.id===message.payload.moduleId);if(index<0)return this.error(message,'ModuleNotFound')
      const item=this.modules[index];if(item.isBusy)return this.error(message,'ModuleBusy');if(item.isExecutionBlocked)return this.error(message,'ModuleExecutionBlocked')
      if(message.command==='modules.load'){
        if(!item.canLoad)return this.error(message,'ModuleOperationUnavailable')
        this.modules[index]={...item,runtimeState:'Loaded',canLoad:false,canActivate:true,canOpen:true,canDeactivate:false,canUnload:true}
      }else if(message.command==='modules.activate'){
        if(!item.canActivate)return this.error(message,'ModuleOperationUnavailable')
        this.modules[index]={...item,runtimeState:'Running',canLoad:false,canActivate:false,canOpen:true,canDeactivate:true,canUnload:true}
      }else if(message.command==='modules.open'){if(!item.canOpen)return this.error(message,'ModuleOperationUnavailable')}
      else if(message.command==='modules.deactivate'){
        if(!item.canDeactivate)return this.error(message,'ModuleOperationUnavailable')
        this.modules[index]={...item,runtimeState:'Deactivated',canActivate:true,canOpen:true,canDeactivate:false,canUnload:true}
      }else{
        if(!item.canUnload)return this.error(message,'ModuleOperationUnavailable')
        this.modules[index]={...item,runtimeState:'Unloaded',canLoad:true,canActivate:false,canOpen:false,canDeactivate:false,canUnload:false}
      }
      return this.ok(message,this.moduleSnapshot())
    }
    if(message.command==='modules.setStartupAuthorization'){
      if(this.phase!=='Activated')return this.error(message,'BridgeNotActivated')
      if(Object.keys(message.payload).length!==2||typeof message.payload.moduleId!=='string'||!message.payload.moduleId.trim()||typeof message.payload.enabled!=='boolean')return this.error(message,'InvalidPayload')
      const index=this.modules.findIndex(item=>item.id===message.payload.moduleId);if(index<0)return this.error(message,'ModuleNotFound')
      const item=this.modules[index];if(item.isStartupAuthorizationBusy||item.isBusy)return this.error(message,'ModuleBusy');if(item.isExecutionBlocked)return this.error(message,'ModuleExecutionBlocked');if(!item.canChangeStartupAuthorization)return this.error(message,'ModuleOperationUnavailable')
      this.modules[index]={...item,isStartupEnabled:message.payload.enabled,startupAuthorizationState:message.payload.enabled?'Enabled':'NotEnabled'}
      return this.ok(message,this.moduleSnapshot())
    }
    if(message.command==='logs.getSnapshot'){if(this.phase!=='Activated')return this.error(message,'BridgeNotActivated');if(Object.keys(message.payload).length!==0)return this.error(message,'InvalidPayload');return this.ok(message,{generatedAt:'2026-07-25T12:00:03.000Z',entries:[{timestamp:'2026-07-25T12:00:01.000Z',level:'Information',category:'Application',message:'Session started.'},{timestamp:'2026-07-25T12:00:02.000Z',level:'Warning',category:'Modules',message:'Example warning.'},{timestamp:'2026-07-25T12:00:03.000Z',level:'Error',category:'Bridge',message:'Example error.'}]})}
    if(message.command==='settings.setUpdatePreferences'){
      if(this.phase!=='Activated')return this.error(message,'BridgeNotActivated')
      if(Object.entries(message.payload).some(([key,value])=>!(key in this.updatePreferences)||(key.endsWith('OnStartup')?typeof value!=='boolean':!validUpdateInterval(value))))return this.error(message,'InvalidPayload')
      this.updatePreferences={...this.updatePreferences,...message.payload};return this.ok(message,this.settingsSnapshot())
    }
    if(message.command==='settings.getSnapshot'){if(this.phase!=='Activated')return this.error(message,'BridgeNotActivated');if(Object.keys(message.payload).length!==0)return this.error(message,'InvalidPayload');return this.ok(message,this.settingsSnapshot())}
    if(message.command==='settings.setLanguage'){if(this.phase!=='Activated')return this.error(message,'BridgeNotActivated');const value=message.payload.languageCode;if(Object.keys(message.payload).length!==1||value!=='system'&&value!=='zh-CN'&&value!=='en-US')return this.error(message,'InvalidPayload');this.configuredLanguageCode=value;this.effectiveLanguageCode=value==='system'?'en-US':value;return this.ok(message,this.settingsSnapshot())}
    if(message.command==='settings.setAppearancePreset'){if(this.phase!=='Activated')return this.error(message,'BridgeNotActivated');const value=message.payload.appearancePresetId;if(Object.keys(message.payload).length!==1||value!=='qing-default'&&value!=='neon-circuit'&&value!=='greenline'&&value!=='aurora-flow'&&value!=='qing-nova')return this.error(message,'InvalidPayload');this.appearancePresetId=value;return this.ok(message,this.settingsSnapshot())}
    if(message.command==='settings.setThemeMode'){if(this.phase!=='Activated')return this.error(message,'BridgeNotActivated');const value=message.payload.themeMode;if(Object.keys(message.payload).length!==1||value!=='system'&&value!=='light'&&value!=='dark')return this.error(message,'InvalidPayload');this.themeMode=value;return this.ok(message,this.settingsSnapshot())}
    if(message.command==='settings.setFont'){if(this.phase!=='Activated')return this.error(message,'BridgeNotActivated');const value=message.payload.fontId;if(Object.keys(message.payload).length!==1||typeof value!=='string'||!this.fonts.some(font=>font.id===value))return this.error(message,'InvalidPayload');this.fontId=value;return this.ok(message,this.settingsSnapshot())}
    if(message.command==='settings.importFont'){if(this.phase!=='Activated')return this.error(message,'BridgeNotActivated');if(Object.keys(message.payload).length!==0)return this.error(message,'InvalidPayload');return this.ok(message,{disposition:'Cancelled',snapshot:this.settingsSnapshot()})}
    if(message.command==='settings.refreshFonts'){if(this.phase!=='Activated')return this.error(message,'BridgeNotActivated');if(Object.keys(message.payload).length!==0)return this.error(message,'InvalidPayload');return this.ok(message,this.settingsSnapshot())}
    if(message.command==='settings.setShowLogsInSidebar'){if(this.phase!=='Activated')return this.error(message,'BridgeNotActivated');if(Object.keys(message.payload).length!==1||typeof message.payload.showLogsInSidebar!=='boolean')return this.error(message,'InvalidPayload');this.showLogsInSidebar=message.payload.showLogsInSidebar;return this.ok(message,this.settingsSnapshot())}
    if(message.command==='settings.setMainWindowCloseBehavior'){if(this.phase!=='Activated')return this.error(message,'BridgeNotActivated');const value=message.payload.mainWindowCloseBehavior;if(Object.keys(message.payload).length!==1||value!=='Ask'&&value!=='MinimizeToNotificationArea'&&value!=='ExitApplication')return this.error(message,'InvalidPayload');this.mainWindowCloseBehavior=value;return this.ok(message,this.settingsSnapshot())}
    if(message.command==='settings.setWindowSize'){if(this.phase!=='Activated')return this.error(message,'BridgeNotActivated');const {width,height}=message.payload;if(Object.keys(message.payload).length!==2||!Number.isInteger(width)||!Number.isInteger(height)||typeof width!=='number'||typeof height!=='number'||width<760||width>7680||height<520||height>4320)return this.error(message,'InvalidPayload');this.windowWidth=width;this.windowHeight=height;return this.ok(message,this.settingsSnapshot())}
    if(message.command==='settings.getCurrentWindowSize'){if(this.phase!=='Activated')return this.error(message,'BridgeNotActivated');if(Object.keys(message.payload).length!==0)return this.error(message,'InvalidPayload');return this.ok(message,{width:1100,height:720})}
    if(message.command==='settings.setStartupFullscreen'){if(this.phase!=='Activated')return this.error(message,'BridgeNotActivated');const {enabled}=message.payload;if(Object.keys(message.payload).length!==1||typeof enabled!=='boolean')return this.error(message,'InvalidPayload');this.startupFullscreen=enabled;return this.ok(message,this.settingsSnapshot())}
    if(message.command==='settings.applyWindowSize'){if(this.phase!=='Activated')return this.error(message,'BridgeNotActivated');if(Object.keys(message.payload).length!==0)return this.error(message,'InvalidPayload');return this.ok(message,{applied:true})}
    if(message.command==='settings.setStartupPresentationMode'){if(this.phase!=='Activated')return this.error(message,'BridgeNotActivated');const value=message.payload.startupPresentationMode;if(Object.keys(message.payload).length!==1||value!=='MainWindow'&&value!=='Minimized'&&value!=='FloatingBadge')return this.error(message,'InvalidPayload');this.startupPresentationMode=value;return this.ok(message,this.settingsSnapshot())}
    if(message.command==='settings.setLaunchAtLogin'){if(this.phase!=='Activated')return this.error(message,'BridgeNotActivated');if(Object.keys(message.payload).length!==1||typeof message.payload.enabled!=='boolean')return this.error(message,'InvalidPayload');if(!this.canConfigureLaunchAtLogin)return this.error(message,'SettingsMutationUnavailable');this.launchAtLogin=message.payload.enabled;return this.ok(message,this.settingsSnapshot())}
    if(message.command==='settings.repairStartupRegistration'){if(this.phase!=='Activated')return this.error(message,'BridgeNotActivated');if(Object.keys(message.payload).length!==0)return this.error(message,'InvalidPayload');if(!this.canRepairStartup)return this.error(message,'SettingsMutationUnavailable');this.canRepairStartup=false;this.launchAtLogin=true;return this.ok(message,this.settingsSnapshot())}
    return this.error(message,'UnknownCommand')
  }
  subscribe(listener:(event:BridgeEvent)=>void){this.listeners.add(listener);return()=>this.listeners.delete(listener)} emit(event:BridgeEvent){this.listeners.forEach(x=>x(event))}
  dispose(){this.disposed=true;this.nonce=null;this.sessionToken=null;this.listeners.clear()}
  private randomToken(){return crypto.randomUUID().replaceAll('-','')+crypto.randomUUID().replaceAll('-','')}
  private settingsSnapshot(){const options=[{code:'system' as const,displayName:'System Default',nativeName:'跟随系统'},{code:'zh-CN' as const,displayName:'Simplified Chinese',nativeName:'简体中文'},{code:'en-US' as const,displayName:'English',nativeName:'English'}];const selected=options.find(option=>option.code===this.configuredLanguageCode)!;return{...this.updatePreferences,generatedAt:new Date().toISOString(),appearancePresetId:this.appearancePresetId,themeMode:this.themeMode,font:this.fonts.find(font=>font.id===this.fontId)!,fonts:this.fonts,language:{code:this.configuredLanguageCode,effectiveCode:this.effectiveLanguageCode,displayName:selected.displayName,options},showLogsInSidebar:this.showLogsInSidebar,mainWindowCloseBehavior:this.mainWindowCloseBehavior,windowWidth:this.windowWidth,windowHeight:this.windowHeight,startupFullscreen:this.startupFullscreen,closeBehaviorMessage:'The selected behavior applies the next time the main window is closed.',launchAtLogin:this.launchAtLogin,canConfigureLaunchAtLogin:this.canConfigureLaunchAtLogin,canRepairStartup:this.canRepairStartup,startupPresentationMode:this.startupPresentationMode,startupBackend:'Registry Run',startupStatus:this.canRepairStartup?'Degraded':'Healthy',startupMessage:this.canRepairStartup?'Windows startup registration requires repair.':'Windows startup registration is healthy.'}}
  private moduleSnapshot():ModuleSnapshot{return{generatedAt:new Date().toISOString(),modules:this.modules.map(item=>({...item,errors:[...item.errors],permissions:[...item.permissions]}))}}
  private ok(r:BridgeRequest,payload:unknown):BridgeResponse{return{protocolVersion,requestId:r.requestId,success:true,payload,error:null}}
  private error(r:BridgeRequest,code:string):BridgeResponse{return{protocolVersion,requestId:r.requestId,success:false,payload:{},error:{code,message:'Mock bridge rejected the request.'}}}
}
export const mockReadyPayload={assetBuildId,documentReadyState:'complete' as const,transportMode:'Mock' as const}
