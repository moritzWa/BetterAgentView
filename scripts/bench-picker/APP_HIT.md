# Priority-hit metadata: matched global-barrier and unheld APP proof

## Outcome: causal history path PASS; unheld acceptance FAIL

Exact190af1f renders the real current-query FAST99 history answer with actual storedtitles,cwd and snippets while the GLOBAL inventory worker is physicallyblocked BEFOREcatalogread/refresh/prepare/publish. The history-only case renders at45.14ms, properselectedID Enter is verified whileloading=true/complete=false, andglobalworkduringbarrier=0. This proves independence from the previous12850-rowcatalogload/15kprepare path. Baseline339 has no suchproper FASTrender underglobalhold.

That is a CAUSALdiagnostic, not unheldacceptance. The corresponding unheldhistoryquery firstanswer is104.04ms, failing100ms, andoneUIbusy64.6ms exceeds16ms. Candidateunheldwarmfinalp9572.97ms passes100. Heldlead hydratesmetadata but itsactualtoprowsstaypreexistingOpenCodelabelmatches; no newlyproperFASThistoryrowwasobservedontop10, soitsglobalgatehitsboundedfailuredeadline. Thatcoveragefailureisretained, notrelabeledsuccess.

All32completefinalmetadata/snippet-map/orderexports match; allfinaltarget/staleEnteractionsPASS; selectedID0driftthroughauthoritativeEOF8/8; finalEOFafterfreshdone8/8; no falsecomplete whileglobalheld. No fullmatrix/install/merge or rerun.

## Immutable sources and exact eight-case design

Baseline3390175fa947f30ec7e936fa922e48e462970f0c versus candidate190af1f20dd0326439e01b175e9dcec51e42ff3e. Parentverifiedpushedgreenreceipt; exactfetchedcommit/cleanownworktrees. OneRust1.75full1272lib+23CLI+allnonignoredintegration/doc+strictalltargetsClippy/fmtPASS,4sourcehashesunchanged before/after, receipt embeddedin hitapp-status.json/priorityapp-status.json. Runtimea1c10dmetadataAPI plus190Appprojection; productioncodefrozen.

Ownexactworktrees app-hit-base/app-hit. Same surgical structuredobserver/fencedactions inboth, plusidenticalglobalinventory/freshbarriers anddetailedrenderedtopmetadataobserver. No oldApp/terminalbodyoverlay. Allsource/harnessuploadhashesverified. Bothserialreleasebuilds in ONEfinite nativebackgroundjob thenexactly8actualAPPcases, oneterminalwake/no progresspolling/rearming. Staged2010324.

BaselineSHA256333a06e3907ece7f6d85abc9d9188a4f5c741758d9c349e468f4b8f1d4ffb3a0; candidate6e1fa0bb39ef48d41f1a11fe7d2d52d26780c6c05ccbdb426eda79ea972110ff. Binaryhashesnewbecausebothhavechangedbarrier/detailedmetadataobservers, notcachedoldbaseline timings.

Fourheldcases(2queries*2arms) thenfourunheld(2queries*2arms), armorderbaseline→candidateheld andcandidate→baselineunheld, queryorderreversed forunheld. ThisisNOTtworepeatspercondition:onefreshAPP/query/arm/condition, smallnreportedhonestly. Same60/90/120mstypingvisits,42keys/arm/condition84keys/armtotal168total;32exports16/query. RawPTY+pyte160x50/23rowpopup, fullfrozen15315eligibleIDs/all3completeproviderindices673318documents. SameCLI/pathstub/refreshdisabled, runtimeClaude/Codex/OpenCodecoverage8/8. NoDBmutation/backfill/reset/subset/cacheflush/newtargetquery. SearchROmetadataquerykeptunblocked.

No actualcoldcacheclaim: freshAPP/reader only, sharedhost/gVisorcacheunflushed. OneEXPLAINpersamefileprovider beforethecases canwarm schema/indexmetadatapages; includedforbotharms, notacoldtest. NoSQLvariant/sweep/fullcatalogquery.

## Gate mechanics and measured limits

Botharmsinventoryworkerwaits BEFOREprocessingList andCatalog, beforeglobalcatalogread/refresh/prepare/publish. GlobalreleaseonlyafterobservedcurrentFASTpropermetadataactualrender (andfencedEnterreceipt) OR2sboundedno-renderdeadline. No inputdelay: querywrittenimmediatelyaftersamepopup-visiblegate. Onlyscriptedtestnavigationwaitsforrender/deadlineintheHELDdiagnostic.

Separatefreshgateisarmedfromlaunchandphysicallywaits750mswhenfreshworkerreachesitsproviderclosure. **Importantordering:** productionqueuesfreshafterListcachedpublication; whileglobalListbarrierisheld,freshhasNOTyetbeenqueued/entered. At45msproperrenderfreshgateisarmed/unreleasedandnofreshproviderworkhasbegun, buttherearenottwosimultaneouslyenteredworkerwaits. Afterglobalrelease,freshworkerentersitsseparate750mshold, thenactualfreshlisting. We didnotrewriteproductionqueuingtofakefreshentry. Rawproofexplicitlyfresh_entered=falseatFASTcapture. Thusglobalworkblocked+freshworknotstartedcausalindependenceisproven; simultaneousphysicalfresh-entryatcaptureisunexercised.

Candidateheldarchivlicproperrender45.14ms; exactEnterprocessedwhilecurrent=true/indexed_count99/search_complete=false/loading=true. Globalreleasewritten79.49msrelativequery, runtimeexit79.14ms, actualfreshgateentry96.14ms andfreshreleasewritten850.75ms. FullEOF962.14ms. Controllerreleasesaftertheproof's25msactionreceiptwindow, notaftera100msexpectation. Gateeffecttimingsneverusedasunheldacceptance.

Bothbaselineheldcasesandcandidateheldleadreleaseon2sboundeddeadline. Globalgate8sRusthardlimitnevertriggered. No heldcasehasglobalcatalogread/prepare/provisionaleventsBETWEENentryandrelease. No heldframefalselycompletesinventory. Noinputhold/corpuschange/fullworkerbypass.

## Actual APP wall times

msfromactualquerywrites; label/echo areseparatefromhistory. Leadtoprowsarelabelmatches, nothistory. Fullinitialincludesupstreamwaitingforheldcases, reportedseparatelynotclaimed100mspass. Concurrentproviderdurationsnotadded.

|Mode/arm/query|Echo|Label|Firsthistorytop|Authoritative EOF|Fullvisible answer|UIbusy max|
|---|---:|---:|---:|---:|---:|---:|
|held/baseline/lead|2.46|2.46|none|2843.46|2843.46|47.10|
|held/baseline/archiv lic|0.66|none|272.66|2819.66|2819.66|9.30|
|held/integrated/lead|0.12|0.12|none|2812.12|2812.12|10.40|
|held/integrated/archiv lic|0.14|none|45.14|962.14|962.14|13.50|
|unheld/integrated/archiv lic|32.04|none|104.04|315.04|315.04|64.60|
|unheld/integrated/lead|0.52|0.52|none|186.52|248.52|9.70|
|unheld/baseline/archiv lic|20.80|none|277.80|441.80|441.80|146.10|
|unheld/baseline/lead|1.08|1.08|none|239.08|320.08|10.00|

Unheldcandidate firsthistory104.04msFAIL100 versusbaseline277.80ms; no roundingto100/nooutlierdiscard. Leadfirstlabels remainusefulbutdonotproveFASThistorymetadataontop. Candidateunheldinitialfull248.52/315.04ms stillincludesfreshlisting/finalauthority; notfalsecomplete. Singleisolatedquerysampleperconditionisnotrobustp95.

Heldcandidatelead actualmetadataqueries1/1/1 at3.12ms(Claude) and255/255/255 at47.12ms(Codex), then<=64-rowpriorityUIbatches. Renderedtop10remainpreexistingOpenCodelabelchoices (noindexedhistorymatch/sourcecwd), despiteFASTcombined260ready~65ms. No propernewmetadata-toprowproofcaptured; testgatehonestlytakesdeadline. Thisisvisible-coverage/rankinglimitation, notclaimthatthequerydidnothydrate.

## Actual O(hits) metadata query and physical render proof

ExactcandidateSQL:

	SELECT c.name,c.cwd,c.updated_ms FROM documents d CROSS JOIN file_catalog c ON c.source=d.source WHERE d.id=?1 AND d.root=?2 AND c.id=?3

Authoritative exactstring/queryplans are in app-hit-query-plan.json.

Actualread-onlyEXPLAINonthefullfrozenClaudeandCodexindices reports BOTH:
- SEARCH d USING INTEGER PRIMARY KEY(rowid=?)
- SEARCH c USING INDEX sqlite_autoindex_file_catalog_1(source=?)
- NO SCAN.

ExecutedonlyEXPLAIN, notthedataquery/sweepfromPython; SQLiteopenedmode=ro/query_only. Python3.12emitsparameterbindingdeprecationwarnings;planssuccessfullyreturned,rawjobwarningsretained. ActualproductionmetadataqueriesexecuteinexistingsearchROconnection pervaliddistinctFASTroot, readiness/schemaonce. OpenCodenonfileindexreturnsnometadatawithoutcatalogscan; searchrecallunchanged.

ActualheldarchivlicCodexphasehits89/probes89/hydrated89,took440.587µs at38.14ms; OpenCodeadds10matchestototalFAST99. Do NOTcallthis99filecatalogprobes:actual89filehits+10nonfilehits. Unheldsamephase89/89/89,took342.753µs at97.04ms. Phasecountsarenotguessedfromcorpus. UIpriorityconsumed64changed64 then64changed25 then50changed0 (partial/finalFASTstreamduplicatesbounded64), taking0.160/0.025/0.010msheld;unheld0.110/0.026/0.013ms. No13500rowwalkrequiredfortheobservedproperanswer.

Held45.14msphysicalPTYcapture shows89of2556/loading saved sessions,actualstoredtitleprefix<environment_context…>,Codexcwdpathandmatchingassayarchive/licensing snippet. Thetitlesarethestoredcatalogtitles,notinternalIDfallbacksorfabricatedfriendlynames. SelectedID codex:host:01a23fb2-262c-7a73-aef5-2a5f70f6102b hasrealname/cwd/snippet,priority_origin=true. FencedEnterreceiptmatchesEXACTIDwithcurrentFAST99/loadingtrue/search_completefalse whileglobalreleaseabsent. Fullscreen+topmetadata/actions in app-hit-held-integrated-archiv_lic.json/ app-hit-proof.json. Noactualsessionopened.

## Warm typing and UI acceptance, conditions kept separate

|Condition/arm|Meaningfultyping n|First p50/p95/maxms|Wholequeryfinal n|Final p50/p95/maxms|Coalesced|
|---|---:|---:|---:|---:|---:|
|held339|42|7.63/11.27/20.78|6|65.27/89.33/89.33|0|
|held190|42|7.97/12.82/15.51|6|65.52/113.45/113.45|0|
|unheld339|42|8.06/13.10/23.17|6|65.08/161.31/161.31|0|
|unheld190|42|7.25/11.09/15.09|6|63.86/72.97/72.97|0|

Unheldcandidatewarmfinal100PASS,heldcandidate113msFAILretainednotmixedorhidden. All741popupobservations23rows(225+176+168+172);zero literalNo matching/no loading-frameerrornotice. All168typingkeysretained,zero coalesced.

All>=16msUIstretchesretained,includingseed/open/draw;noneoverlapsmapexport:
- heldbaselinelead47.1ms(end1796402090128).
- unheldcandidatearchivlic64.6ms(end1796402111112).
- unheldbaselinearchivlic146.1ms(end1796402117596).
Othercasesmax<=13.5ms. Unheldcandidate64.6msstretch spansapproximatelyinput-48.56to+16.04ms; actualqueryproviderworkthenstarts~35msafterinput. MetadataPKprobeitself0.343ms, so donotblametheprobealoneforthe104msfirstanswer. No sampledCPUcausalclaimfortheUIstretch(noCPUboundaryinstrumentationinthispair). No rerun/dropnoise.

Same250msread-onlySpaceobserverCPUguest9–89.4%acrossintervals;percaseobserverreadmax8.89/8.40/15.58/13.60/13.59/17.10/13.30/17.59ms. Loadavgstub0/pressure+throttleunavailableerrorsretained,unknownnotzero. Matchedoverheadnotprovennegligible; allCPU/loadrawretained. Rigreserved; no unrelatedusagejobseenbythisobserver(whichdoesnotcollectallprocesscommands),no unsubstantiatedhostcause.

Direct20msAPPsampleRSSmaxheld339299.73MiB/held190306.66/unheld339315.33/unheld190320.11;VmHWMunavailable/truepeakunknown. AggregateSpacewatchdogCSVretained. FinalownAPP/watchdogprocesscheckclean.

## Final parity, selection and actions

All32expectedexports16/query matchcompleteindexedmetadata/distance/partial/timestamp/snippetmapsANDentirecanonicalchoiceorder acrossheld/unheld/arms/initial+typing. lead2510indexed/2506choices;archivlic2204/2169. Threeprovidercoverageverifiedall8logs, no recallhidden/capped. FreshcanonicalFinalrestoresauthorityafterpriorityappendwithoutcountingpriorityrowsasgenuineCatalogmutations. No finalerrorinthisfrozenfreshdataset;no syntheticerrorcaseinactualAPPscope.

All8frozenlatehistorytargetrender/Enter+staleEnterrefusalPASS, plusheldFASTexactEnterPASSinarchivlic. FrozenlatehistoryIDcodex:host:01a23fd5-0b34-7690-9318-f75303ff66d2 differsfromnewFASTselectedID;bothreceiptstypeskeptdistinct. Candidatephysicalfinaltargetrender1468.14msheldarchivlic/825.04msunheldarchivlic includesdeliberateposition2082navigation,notbackendlatency.

IndependentauthoritypinanalysisselectedID0driftuntilfreshEOFall8. Originalgrowth>=128/atleast2countincrementscriterionkept:heldcandidateleadFAIL/heldcandidatearchivlicPASS;unheldcandidatearchivlicFAIL/unheldleadPASS. Thesearenotrelabelled. FullprioritymetadataalreadycontainsmanyIDs,sooldgrowthpredicateisnotidenticaltoauthorityIDstability. EveryAPPfailure=null;runnerexit0becauseitpreservescheckfailureswithoutclaimingacceptancepass. No extraAPPlaunchtomakecoveragefavorable.

## Gate conclusion

CausalglobalinventoryindependenceandactualFASTmetadata/exactEnter provenforhistory-onlyquery;heldleadproper-toprowcoverageunproven. O(hits)PKprobeplan/countsproven,fullfinalparity/actions/authoritystable,upstreampendinghonest. Realunheldhistory104.04msandUI64.6msFAIL,unheldwarmfinal72.97PASS. No broadmatrix/SQLsweep/install/merge/data cleanup. Allfrozenindices/currentbins/oldfailurespreserved. Parent/UI/runtimeownnextscope;noextrarunstarted.
