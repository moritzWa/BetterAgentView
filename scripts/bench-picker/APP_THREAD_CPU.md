# Exact339: two-launch boundary thread-CPU diagnostic

## Answer

**The observed preparation is CPU-dominant, not mostly descheduling.** Full provisional prepares take73.83/76.60ms wall and80/70ms accounted threadCPU (coarse10ms ticks). The actual row-merge/label loop accounts60/70ms CPU in70.69/73.57ms wall. The4.79MB labels are real. Bulk B-tree construction is only1.66–1.74ms wall here and is not the dominant measured loop.

The earlier200–373ms wall outlier did NOT recur in these two authorized launches, so this diagnostic cannot retroactively assign that outlier200msCPU or20msCPU+descheduling. It does rule out the latter explanation for the observed74–77ms prepares. Catalog read/decode/map construction also consumes substantialCPU:70/100ms CPU in108.32/114.39ms wall. Leadcatalog additionally has~38ms non-accounted wall, which may include waiting/descheduling; not identified as a specific service.

Metadata worker priority is actuallynice0/SCHED_OTHER in BOTH launches, matching its creator/UI. It did not inherit history-search worker nice10. No production implementation was changed, no new implementation variant/baseline/matrix/SQL experiment run.

## Scope and immutable evidence

Exactsource3390175fa947f30ec7e936fa922e48e462970f0c in ownworktree /Users/m/Code/agentview-app-threadcpu. Diagnostic-only additions: phaseboundary wall+CLOCK_THREAD_CPUTIME_ID+getrusage(RUSAGE_THREAD), bytes/rows, actualgettid/nice/policy/procstat, UIbusyboundaryCPU. No clock/syscall inper-rowloop. Sourcepatch/newmodule/hashmanifest published. Both fresh actualAPP launches use the exactsame diagnosticbinary/full frozenrealindices:lead once, archivlic once. No benchmarkbaseline changed.

One finite queued nativebackgroundjob built once then ran exactlytwo launches; it wokeonce atterminalsuccess. No polling/rearmedprogress/extraAPPlaunch. Heavyqueue waitedRAMfloor thenadmitted. Same rawPTY+pyte160x50, true query/target/actions/fullmap observer; existing60/90/120ms typing visits retained inside thetwoAPPs. ProviderCLI/pathstub and refreshdisabled unchanged. Threefullproviderindices15315eligibleinventory/673318documents unchanged. No perrowclock, extraCPUworkload, SQLquery, indexmutation/backfill/reset/cacheflush/Space lifecycle operation.

Unlike the preceding causalheldproviderbench, this diagnostic has NO artificialfresh750msgate. It measures exact339 production scheduling/freshflow with diagnostic observers. Thus its wall timings are not another matchedcandidate comparison or a claimthatalllatencybarsnowpass. Initialreadersfresh, OS/gVisorcacheunflushed/nottruecold.

ExactbinarySHA2567e4ee3218fba68046a0cd0e83fa08cbeb53d7328d28858e86afdf4dada645584. All stagedsource/harnesshashesverified. Instrumentationstaged7cc5210; fullbuildprofile/ELF/symbol/config record app-threadcpu-build.json and rawbuildlog retained.

## Actual architecture and optimization, not assumptions

- Liveguestuname aarch64; rustchost aarch64-unknown-linux-gnu; actualELF64 Machine=AArch64. NativeARMbuild, not an accidentallyemulatedx86/crossarchitecturebinary.
- Actual cargo artifactprofile opt_level=3, debuginfo0, debug_assertions=false, overflow_checks=false, test=false; cargo--release. Runtime probes confirmdebug_assertions=false/target_arch=aarch64/target_os=linux.
- rustc1.98.1/LLVM22.1.8 actuallybuiltthisbinary; owner'sMSRV1.75suite is distinct evidence, not misrepresented as this compiler.
- NoRUSTFLAGS/CARGOprofileoverride inrecordedbuildenv; inspectedproject/homeCargo configsabsent. ELFhas.symtaband.eh_framebutNO.debugsections. Optimizedsymbolsincludeactual picker_label_haystack, cached_inventory, BTreeMapFromIterator paths and boundaryprobe. Symbolsbeingpresentdoesnotmeanadebugbuild.

## CPU-clock capability and quantization

CLOCK_THREAD_CPUTIME_ID andRUSAGE_THREAD succeed. clock_getres reports1ns, but128immediateboundary-probecalls showNOpositivechange bothinpreflight andallthreeactualworker/UIthreadsperlaunch. Acrossactualphases allCPUdeltas are multiples10ms. Treat effectiveobservedquantizationas10ms, not1ns. RUSAGEuser+sys agreewithclockCPU tosamecoarseaccounting.

ExamplesCPU>wall inshortspan (80msCPUvs73.83wall,10msCPUvs1.04wall,30msCPUvs23.92wall) are retainedasquantization, notclamped/faked. ZeroCPU in<10msspan is notproofofidle. Conservativeendpoint uncertainty is ontheorderofone tick each, so ratiosonsub10msphases are notusable. Larger74–114ms phases stillclearlyshowtensofmsCPU, not2msCPU+longsuspension.

RUSAGEvoluntary/involuntaryswitchesread0throughout and /proc/task/schedstat isabsent. Zero is nottrustedasanabsenceofdescheduling inthisenvironment. Stack/wchan unavailable; rawerrorsretained. No fakeprecision or fabricatedschedulerdelay.

## Boundary measurements

Full provisional15315-rowprepare, followedbyseparate authoritativeFinalprepare. CPUms are10msquantized. NestedsubphasesareNOTaddedtooverallCPU; totalincludesboundaryloggingandbytecountoverhead between nestedphases.

|Launch/phase|Wall ms|Thread CPU ms|User ms|Sys ms|Rows|Bytes|
|---|---:|---:|---:|---:|---:|---:|
|lead Codexread/decode/map|108.322|70|40|30|12850|4525884|
|lead cachedunionclone|9.766|10|10|0|12856|4526849|
|lead preparebaselabels|0.115|0|0|0|2467|162897|
|lead borroweddedupe|0.793|0|0|0|12856|4526849|
|lead rowmerge+labels|70.687|60|50|10|15315|4526849|
|lead bulkmaps|1.744|10|10|0|15315|4526849|
|lead provisionalpreparetotal|73.830|80|70|10|15315|4791861|
|lead finalpreparetotal|27.904|30|20|10|15315|4791861|
|archivlic Codexread/decode/map|114.393|100|80|20|12850|4525884|
|archivlic cachedunionclone|15.886|20|10|10|12856|4526849|
|archivlic preparebaselabels|0.269|0|0|0|2467|162897|
|archivlic borroweddedupe|0.722|0|0|0|12856|4526849|
|archivlic rowmerge+labels|73.572|70|40|30|15315|4526849|
|archivlic bulkmaps|1.656|0|0|0|15315|4526849|
|archivlic provisionalpreparetotal|76.597|70|40|30|15315|4791861|
|archivlic finalpreparetotal|28.167|30|20|10|15315|4791861|

Allfourfullpreparetotals206.498mswall/210msCPU aggregated, quantized. Provisionalrowloop144.259mswall/130msCPU aggregated. No additionofnestedphaseCPU ontototal. Finalrowmerge23.921mswall/30CPUlead and22.628wall/20CPUarchivlic; sameoutputrowcountbutdifferentexistingrowauthority/ownershippath. No falseassumptionallpreparepassesdoidenticalwork.

catalog.read_file_sessions phase includes catalog_generation/is_ready/file_sessionsSQL read+GROUPBY/ORDERBY, decodingintoVec, bulkcollectintoBTreeMap and diagnosticaggregatebytes; notsoleSQLiteexecution. Input-bytecountdiagnosticfullcatalog0.075–0.092ms, laterFinalcount0.069–0.747ms, allretained. Globalunion9.77–15.89mswall and10–20msCPU, notdominantversusread/rowloop.

## Actual hot loop and sampling limit

BoundaryCPU localizespreparecostto the existing loop over sessions.into_iter().zip(first_occurrences): IDposition/eligibilitychecks, name/providerclones, picker_label_haystackconstruction/lowercasing, HiddenSessionRecordpush, fallbackID/newrows accumulation. It does NOTlocalizeto bulkmaps, borroweddedupe orinitial2467baselabels. Theloopisexactlywhatprepare.row_merge_and_labels surrounds; these are actualtimedCPUreceipts, not source-basedprediction.

A trueinstruction/stackprofile INSIDEthatloop was notavailable in theauthorizedtwolaunches: perfandgdbabsent, /proc/task/stack andschedstatmissing in gVisor, wchanmissing. Actualattempts/errorsretained. No thirdlaunch/rebuild/toolinstallation/samplingCPU-sweep was run. SymbolsdisassemblycanmapknownfunctionsbutisNOTapretendedruntimehotsample. Nextsamplingtarget, ifseparatelyauthorized, is thisrowmerge/labelconstruction/allocationloop (andcatalogread/decode), notanotherBTreeimplementationvariant. SysCPU10–30ms meansallocator/page/kernelinteractionmaymatter, but thisdiagnosticdoesnotprovewhichalloccallorbyteoperationconsumedit.

## Label bytes and allocation scope

Eachfull15315-rowinventory owns **4,791,861labelbytes** (4.792decimalMB/4.570MiB), average313bytes/row, versusopening2467labels162,897bytes. Fullcachedsessionsinputsum4,526,849bytes(id+name+cwd+transcript); Codexalone4,525,884bytes across12850rows, Claude965bytes6rows. Countedbytesexcludecapacityslack/structheaders/providerenum/duplicateclones; nottotalallocatedbytes ormemorytraffic. Vec/BTree/recordallocationsareadditional. No5MBlabelclaimwasguessedfromDBfilesize.

## Actual priorities, runnable contenders and limits

Boundarygetpriority andtaskstat confirmmetadataworkerTIDs59111/59229 nice0, policy0(SCHED_OTHER), kernelpriority20. UIandfreshcreatoralso0/20; a separate historyworker59112/59230 is nice10/priority30. MetadataworkerdoesNOTinheritbackgroundnice10. No schedulingpriority/serviceconfigurationchanged.

A singlelowfrequency250msobservercollectsSpaceCPU/load/processcmd+stat and actualAPPthreadstat beforelaunchthroughcompletion, no perrowcalls. AtcapturedintervalsSpaceCPUtime accruesmainlyto APPandthePythonPTY/pyteharness:
- lead:APP85ticks, Pythonharness82ticks; watchdog1tick/stubcodexservice1tick; desktopservices0observedticks.
- archivlic:APP271ticks, Pythonharness185ticks; watchdog4ticks/stubcodexservice2ticks.
Theseareobservedprocesscounterdeltasoverdifferentlengthwindows, notfullruntimeexactCPU; shortlivedthreads/processesmaybemissed. ThePythonharnessisarealrunnablecontender, notanassumedexternaldesktopservice. ThisdoesnotproveitharmedmetadataCPU orcausedearlier373msoutlier.

ActualmetadataworkerR/Sstatescaptured, UImostlyS, transientAPPthreadsR; no runnablewaittimeavailable. /proc/loadavgstub0 andcgroupthrottle/pressuremissing: throttlingandhostcontentionUNKNOWN. Cannotidentifyaparticularhostservicefromtheseguestrecords. Observermaxwallread14.57mslead/33.32msarchivlic; wallnotCPU, lowfrequencybutnotprovennegligible. Itisdiagnosticnotperformancepassmeasurement. Perprocess/threadpriority/state/CPUdeltas+commandsandallavailabilityerrorspublishedinapp-threadcpu-analysis.json/rawAPPJSON.

## UI and correctness/noise

UIbusyintervals>=8ms haveactualthreadCPUboundaryreceipts:lead10.906/10CPU,9.504/0CPU,10.369/0CPU;archivlic10.021/10,8.128/10,8.044/10,10.131/0,8.974/0. Originalwatchdogbusyreceiptsalign. **No>=16msUIstretch occurred** inthese twolaunches, so thisdiagnosticcannotclassifytheprior37msUIoutlierCPUversusdescheduled. No syntheticjankorrepeatrunwasusedtomakeoneappear. ZeroCPUinshortspansmeansbelowtickresolution, notfreeUI.

BothAPPfailure=null, alltargetrender/Enter+staleEnterrefusalchecksPASS;leadearlypinPASS/archivliclegacygrowthpredicateFAILretained. Eightfullmapexportsarepresent(4/query). Originalfullrecall/providerdata kept; thisisnotanotheracceptancepassoramigrationtest. MaxsampledRSS~232/312MiB with250mssampling, nottruepeakandnotcomparablysampledtotheold20msseries. No processesleftfromjob; finalAPP/watchdogcheckclean.

## Conclusion and freeze

ObservedprepareworkusesroughlyitswalltimeinthreadCPU. Actualhotphaseisrowmerge/labelconstruction, withsubstantialcatalogread/decodeCPUtoo; metadataworkernotnice-demoted. Earlier200–373ms/UI37outliersunreproduced, hostdeschedulingcauseUNKNOWN. Realhotsamplestackunavailableintwolaunchscope, blockerexplicit. Nativeoptimizedrelease/debugarchitecturemistakeruledoutbyactualprofile/ELF/runtimeprobes/hash. No implementationvariants, SQLqueries, matrix, install, merge, data cleanup or extraAPP launches. Fulloriginalindices/currentbinaries/Spacepreserved. Runtime/UIremainfrozenpendingparentdecision.

## Shared-Space usage-history load advisory

After the diagnostic completed, parent relayed a concrete notice that another session used the SAMEbench-picker2 under /home/cua/usage-history-check for queued Rust builds/tests+PTY. Their work is reportedfinished/no corpusmutation; exactoverlap/cleanupwindow is not yetrelayed. Old failedpairs remainretained, and thisnotice is NOTyetclaimedastheircause.

This diagnostic's observedprocesswindows are2026-12-04T16:09:49.814625–16:09:51.620598Z (lead) and16:09:52.138771–16:09:56.027338Z (archivlic). Every250mssnapshot includesallguestprocesscommands/stat; ZEROcapturedcommandscontainusage-history-check,cargoorrustc. That doesnotruleoutsub250msoverlaporworkoutsideobservedwindows. Build-stageoverlapisnotruledout,butbuildtimingsarenotusedasAPPphaseCPUevidence. No furtherbuild/tests/APPs startedbecauseoftheadvisory. Parentreservedrigagainstfutureunrelatedwork. ActualphaseCPUmeasurementsstandwiththesecoveragelimits; exactoverlapawaitsauthoritativepeerwindow.

## Authoritative peer overlap bounds (UTC, Dec4)

Parentrelayedconservativepeerbounds fromsession-d007c5efe7b235f5e5e080a7, recordedread-only; NOTarunreason:

|Usage-history work|UTCbound|Caveat|
|---|---|---|
|Baselinebuild|14:48–14:50|conservativebound|
|BaselinePTY|14:50–14:51|conservativebound|
|Baseline librarytests|14:51–14:53|conservativebound|
|Featurebuild+PTY|14:51–15:24|includesqueuewait|
|Featurelibrarytests|14:53–15:24|includesqueuewait; actualcompile~39s/PTY~12s/lib~28s, notcontinuousCPU|
|Compatibilitybuild+PTY|15:56–15:57|conservativebound|
|Clippy|15:58–15:59|conservativebound|
|MatchedPTY|15:59–16:00|conservativebound|
|Jitterbuild/tests/PTY|16:07–16:09|survivingmetadataEXACTouterjob16:08:02–16:08:59|
|Cleanupcomplete|16:10|cleanupmayoverlapdiagnostic; nomorejobs|

OurCPUdiagnosticprocesssnapshots16:09:49.815–16:09:56.027Z startAFTERlast exactjobend16:08:59. Cleanupmayoverlap; nocontinuousCPUclaim. Earlierbroadboundsincludequeuewait anddonotprovethreadsusedCPUthroughout. AlloldfailedAPPpairsremainpublishedunchanged; nofailurediscardedandnocauseretroactivelyasserted. TheSpaceisnowreservedagainstunrelatedjobs. Noextratest/build/APP/SQLquerybecauseofthisnotice. Runtime/UI next O(fast-hit-ID)metadataAPIcandidateisinprogress; norununtilpushedgreenexactreceipt.
