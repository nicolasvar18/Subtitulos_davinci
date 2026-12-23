//! Short lists of function words, one per language.
//!
//! They tell the formatter which words lean on the next one ("the", "de"),
//! which open a new part of the sentence ("and", "porque") and which belong to
//! the one before ("pas", postpositions). A missing or doubtful entry only
//! makes a break a little better or worse: it never changes the text.

use once_cell::sync::Lazy;
use std::collections::HashMap;

/// What a word does in a sentence, as far as ending a line is concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub(super) enum Role {
    /// Articles, possessives, demonstratives: "the", "nuestra", "ein".
    Determiner = 1,
    Preposition = 1 << 1,
    /// Joins equals: "and", "pero", "oder".
    Conjunction = 1 << 2,
    /// Opens a clause: "that", "porque", "qui".
    Relative = 1 << 3,
    /// Unstressed words that need the verb after them: "se", "ne", "gli".
    Clitic = 1 << 4,
    /// Subjects: "she", "ils".
    Pronoun = 1 << 5,
    /// Auxiliary and linking verbs: "has", "está", "sont".
    Auxiliary = 1 << 6,
    Negation = 1 << 7,
    /// Qualifies the next word: "very", "más", "tous".
    Degree = 1 << 8,
    /// Numbers in words.
    Number = 1 << 9,
    /// Comes before a name: "Dr", "doña", "Herr".
    Title = 1 << 10,
    /// Shortened words that take a period before a number: "vol", "núm".
    Abbreviation = 1 << 11,
    /// Pronouns that follow their verb: "them".
    Object = 1 << 12,
    /// Belongs to the word before it: "pas", "ago", postpositions. With
    /// [`Role::Preposition`] too, it can be either: "lag behind", "behind a tree".
    Follower = 1 << 13,
}

/// A set of roles: one word can have several.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Roles(u16);

impl Roles {
    pub fn has(self, role: Role) -> bool {
        self.0 & role as u16 != 0
    }

    pub fn any(self, roles: &[Role]) -> bool {
        roles.iter().any(|role| self.has(*role))
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn with(self, role: Role) -> Self {
        Self(self.0 | role as u16)
    }

    pub fn without(self, role: Role) -> Self {
        Self(self.0 & !(role as u16))
    }
}

#[derive(Debug)]
pub(super) struct Language {
    pub code: &'static str,
    /// "3. Oktober": a number and a period make an ordinal, not a sentence end.
    pub ordinal_period: bool,
    /// Every noun is written with a capital, so capitals say little about names.
    pub capital_nouns: bool,
    words: &'static [(Role, &'static str)],
}

const fn language(code: &'static str, words: &'static [(Role, &'static str)]) -> Language {
    Language { code, ordinal_period: false, capital_nouns: false, words }
}

const fn with_ordinals(language: Language) -> Language {
    Language { ordinal_period: true, ..language }
}

use Role::*;

/// The most spoken of the languages a text could equally be in comes first.
static LANGUAGES: &[Language] = &[
    language("es", &[
        (Determiner, "el la los las un una unos unas este esta estos estas ese esa esos esas aquel aquella aquellos aquellas mi mis tu tus su sus nuestro nuestra nuestros nuestras vuestro vuestra vuestros vuestras cada algún alguna algunos algunas ningún ninguna otro otra otros otras cualquier ambos ambas varios varias muchos muchas pocos pocas gran primer tercer"),
        (Preposition, "a al ante bajo con contra de del desde durante en entre hacia hasta mediante para por según sin sobre tras través antes después cerca lejos dentro alrededor encima debajo detrás delante debido junto frente respecto acerca"),
        (Conjunction, "y e o u ni pero sino"),
        (Relative, "que quien quienes cual cuales cuyo cuya cuyos cuyas donde cuando como porque si aunque mientras pues cuanto qué quién quiénes cómo dónde cuándo cuál cuáles cuánto cuánta cuántos cuántas"),
        (Clitic, "me te se nos os le les lo"),
        (Pronoun, "yo tú él ella nosotros nosotras ellos ellas usted ustedes"),
        (Negation, "no"),
        (Auxiliary, "ha han he has hemos había habían habíamos es son soy eres somos era eran fue fueron está están estoy estás estamos estaba estaban será serán sería va van voy vas vamos iba iban puede pueden puedo podemos podía podían debe deben debemos tiene tienen tengo tenemos tenía tenían hay sea sean seamos fuera fueran haya hayan hubiera hubieran podría podrían debería deberían habría habrían serían estuvo estuvieron estaría pudo pudieron pueda puedan esté estén quiere quieren suele suelen"),
        (Degree, "muy más tan menos casi todo toda todos todas solo sólo bastante demasiado justo ya así dado puesto siempre"),
        (Number, "dos tres cuatro cinco seis siete ocho nueve diez once doce trece catorce quince dieciséis diecisiete dieciocho diecinueve veinte veintiuno veintidós veintitrés veinticuatro veinticinco treinta cuarenta cincuenta sesenta setenta ochenta noventa cien ciento doscientos doscientas trescientos trescientas cuatrocientos quinientos seiscientos setecientos ochocientos novecientos mil miles millón millones medio media"),
        (Title, "sr sra srta sres dr dra don doña prof profa lic ing arq san santo santa fray"),
        (Abbreviation, "núm nro no pág págs art cap vol fig ej aprox av avda tel dpto"),
    ]),
    language("en", &[
        (Determiner, "the a an this these those my your his its our their each every some any no another such 's"),
        (Preposition, "of in to for with on at from by about as into like through after over between against during without before under around among within along across behind beyond near since until till toward towards upon per than via onto instead due according ahead because including outside inside throughout despite beside besides except below above opposite"),
        (Conjunction, "and or but nor yet so"),
        (Relative, "that which who whom whose where when while because if although though unless whether how why what than whenever wherever whoever whatever"),
        (Pronoun, "i he she we they"),
        (Object, "me him them us myself himself herself themselves"),
        (Auxiliary, "is are was were am be been being has have had having do does did will would can could should may might must shall 're 'm 've 'll 'd gonna wanna gotta let's"),
        (Negation, "not never 't"),
        (Degree, "very too more most less least quite really just even only all almost so her many few several both much pretty right enough rather"),
        (Number, "two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen twenty thirty forty fifty sixty seventy eighty ninety hundred thousand million billion trillion half"),
        (Title, "mr mrs ms dr prof sir lord lady st saint gen sen rep gov capt lt sgt rev hon"),
        (Abbreviation, "no nos vol fig approx ch sec pp art"),
        (Follower, "up out off down away back ago along behind over in on through around by across together apart forward"),
    ]),
    language("pt", &[
        (Determiner, "o a os as um uma uns umas este esta estes estas esse essa esses essas aquele aquela aqueles aquelas meu minha meus minhas teu tua teus tuas seu sua seus suas nosso nossa nossos nossas cada algum alguma alguns algumas nenhum nenhuma outro outra outros outras qualquer vários várias muitos muitas poucos poucas ambos ambas"),
        (Preposition, "de do da dos das em no na nos nas num numa nuns numas ao aos à às por pelo pela pelos pelas para pra pro com sem sob sobre entre até desde contra durante após perante segundo conforme deste desta destes destas desse dessa desses dessas daquele daquela neste nesta nestes nestas nesse nessa nesses nessas naquele naquela àquele àquela através antes depois além dentro fora perto longe junto devido acerca apesar frente"),
        (Conjunction, "e ou mas nem porém"),
        (Relative, "que quem qual quais cujo cuja onde quando como porque embora enquanto caso pois quanto"),
        (Clitic, "me te se lhe lhes"),
        (Pronoun, "eu tu ele ela nós eles elas você vocês"),
        (Negation, "não"),
        (Auxiliary, "é são sou somos era eram foi foram está estão estou estamos estava estavam será serão seria tem têm tenho temos tinha tinham vai vão vou vamos ia iam pode podem posso podemos podia deve devem há havia seja sejam esteja estejam fosse fossem tenha tenham tivesse tivessem poderia poderiam deveria deveriam teria teriam seriam pôde quer querem"),
        (Degree, "muito muita mais tão menos quase todo toda todos todas só apenas bastante demais pouco logo já assim dado visto sempre"),
        (Number, "dois duas três quatro cinco seis sete oito nove dez onze doze treze quatorze catorze quinze dezesseis dezasseis dezessete dezassete dezoito dezenove dezanove vinte trinta quarenta cinquenta sessenta setenta oitenta noventa cem cento duzentos duzentas trezentos trezentas quatrocentos quinhentos mil milhão milhões bilhão bilhões meio meia"),
        (Title, "sr sra srta dr dra dom dona prof profa são santo santa eng"),
        (Abbreviation, "pág págs art nº núm vol cap fig"),
    ]),
    language("fr", &[
        (Determiner, "le la les l' un une des ce cet cette ces mon ma mes ton ta tes son sa ses notre nos votre vos leur leurs chaque quelque quelques plusieurs aucun aucune quel quelle quels quelles certains certaines autre autres"),
        (Preposition, "à au aux de du d' en dans par pour sur sous avec sans chez vers entre contre depuis pendant avant après dès jusque jusqu' selon malgré parmi devant derrière travers afin lors près autour grâce quant loin auprès hors"),
        (Conjunction, "et ou mais ni or donc car puis"),
        (Relative, "que qu' qui dont où quand lorsque lorsqu' puisque puisqu' si comme comment pourquoi parce quoique"),
        (Clitic, "me m' te t' se s' y ne n'"),
        (Pronoun, "je j' tu il elle on nous vous ils elles c'"),
        (Auxiliary, "est sont était étaient a ont ai as avons avez avait avaient suis es sommes êtes sera seront serait va vont vais peut peuvent peux doit doivent faut pourrait pourraient devrait devraient aurait auraient seraient soit soient ait aient pouvait pouvaient devait devaient fut furent faudrait veut veulent"),
        (Degree, "très plus moins trop aussi assez tout toute tous toutes même presque peu bien encore déjà si alors tandis ainsi tant"),
        (Number, "deux trois quatre cinq six sept huit neuf dix onze douze treize quatorze quinze seize vingt trente quarante cinquante soixante cent cents mille million millions milliard milliards"),
        (Title, "m mm mme mmes mlle dr pr st ste saint sainte monsieur madame"),
        (Abbreviation, "p pp vol art chap no nos fig env"),
        (Follower, "pas jamais rien guère"),
    ]),
    Language {
        capital_nouns: true,
        ..with_ordinals(language("de", &[
            (Determiner, "der die das den dem des ein eine einen einem einer eines kein keine keinen keinem keiner mein meine meinen meinem meiner dein deine deinen sein seine seinen seinem seiner ihr ihre ihren ihrem ihrer unser unsere unseren unserem unserer euer eure dieser diese dieses diesen diesem jener jene jenes jeder jede jedes jeden jedem welche welcher welches viele vielen einige mehrere manche beide"),
            (Preposition, "in im ins an am ans auf aus bei beim mit nach seit von vom zu zum zur durch für gegen ohne um bis über unter vor zwischen neben hinter während wegen trotz pro laut"),
            (Conjunction, "und oder aber sondern denn sowie"),
            (Relative, "dass daß weil wenn ob als obwohl damit bevor nachdem falls da wie wo was wer warum wann sobald solange"),
            (Pronoun, "ich du er es wir man sie"),
            (Negation, "nicht nie"),
            (Degree, "sehr so mehr ganz fast noch nur auch sogar etwa rund alle allen"),
            (Number, "zwei drei vier fünf sechs sieben acht neun zehn elf zwölf dreizehn vierzehn fünfzehn sechzehn siebzehn achtzehn neunzehn zwanzig dreißig vierzig fünfzig sechzig siebzig achtzig neunzig hundert tausend million millionen milliarde milliarden"),
            (Title, "herr herrn frau dr prof hr fr st sankt könig königin kaiser papst"),
            (Abbreviation, "nr abb bd kap s ca"),
        ]))
    },
    language("it", &[
        (Determiner, "il lo la i gli le l' un uno una un' questo questa questi queste quest' quel quello quella quei quegli quelle quell' mio mia miei mie tuo tua tuoi tue suo sua suoi sue nostro nostra nostri nostre vostro vostra vostri vostre ogni qualche alcun alcuno alcuna alcuni alcune nessun nessuna altro altra altri altre ciascun molti molte pochi poche"),
        (Preposition, "di a ad da in con su per tra fra del dello della dei degli delle dell' al allo alla ai agli alle all' dal dallo dalla dai dagli dalle dall' nel nello nella nei negli nelle nell' sul sullo sulla sui sugli sulle sull' col coi senza verso contro durante sotto sopra dopo fino secondo tramite presso d' entro oltre attraverso prima insieme riguardo vicino lontano fuori"),
        (Conjunction, "e ed o od oppure ma né però"),
        (Relative, "che ch' chi cui quale quali dove dov' quando come com' perché poiché se mentre benché affinché quanto quanti quante"),
        (Clitic, "mi m' ti t' si s' ci c' vi v' ne n' li me te ce ve"),
        (Pronoun, "io tu lui lei noi voi loro"),
        (Negation, "non"),
        (Auxiliary, "è sono sei siamo siete era erano ero ha hanno ho hai abbiamo avete aveva avevano fu furono sarà saranno sarebbe può possono posso possiamo poteva deve devono devo dobbiamo sta stanno sto stava va vanno sia siano abbia abbiano fosse fossero potrebbe potrebbero dovrebbe dovrebbero avrebbe avrebbero sarebbero vuole vogliono"),
        (Degree, "molto molta più così troppo tanto quasi meno tutto tutta tutti tutte solo anche ancora proprio poco assai già dato visto sempre"),
        (Number, "due tre quattro cinque sette otto nove dieci undici dodici tredici quattordici quindici sedici diciassette diciotto diciannove venti trenta quaranta cinquanta sessanta settanta ottanta novanta cento duecento trecento quattrocento cinquecento mille mila milione milioni miliardo miliardi mezzo mezza"),
        (Title, "sig sigg sig.ra dott dott.ssa dr prof prof.ssa ing avv san santo santa don suor"),
        (Abbreviation, "pag art n num vol cap fig"),
    ]),
    language("nl", &[
        (Determiner, "de het een deze dit die mijn jouw zijn haar ons onze hun geen elke elk ieder iedere enkele veel"),
        (Preposition, "in op aan van voor met naar uit bij over onder tegen door om tot tussen zonder na te ten ter tijdens volgens sinds binnen buiten"),
        (Conjunction, "en of maar want"),
        (Relative, "dat wat wie als omdat toen terwijl hoewel waar waarom hoe wanneer zodat"),
        (Pronoun, "ik jij je hij zij ze wij we jullie u men"),
        (Negation, "niet nooit"),
        (Degree, "heel erg zo meer zeer ook nog alle"),
        (Number, "twee drie vier vijf zes zeven acht negen tien elf twaalf twintig dertig veertig vijftig honderd duizend miljoen miljard"),
        (Title, "dhr mevr mr dr prof meneer mevrouw sint koning koningin"),
        (Abbreviation, "nr blz ca"),
        (Auxiliary, "is zijn was waren heeft hebben had hadden wordt worden kan kunnen zal zullen moet moeten"),
    ]),
    language("ru", &[
        (Preposition, "в во на с со к ко у о об от до из за по под над для без при про через между перед после около среди против ради из-за"),
        (Conjunction, "и а но или либо"),
        (Relative, "что чтобы если когда как который которая которое которые кто где куда почему потому пока хотя чем"),
        (Negation, "не ни"),
        (Pronoun, "я ты он она оно мы вы они"),
        (Determiner, "этот эта это эти этого этой тот та те мой моя моё мои твой твоя наш наша наши ваш ваша ваши его её их свой своя свои каждый каждая весь вся все"),
        (Degree, "очень более менее самый самая самое самые почти только"),
        (Number, "два две три четыре пять шесть семь восемь девять десять двадцать тридцать сорок пятьдесят сто двести тысяча тысячи тысяч миллион миллиона миллионов миллиард"),
        (Abbreviation, "г гг стр рис им ул д"),
        (Follower, "бы ли же"),
        (Auxiliary, "был была было были будет будут есть буду можно нужно может могут мог могла могли"),
    ]),
    language("uk", &[
        (Preposition, "в у на з із зі до від для за по під над без при про через між перед після біля проти щодо"),
        (Conjunction, "і й та а але або чи"),
        (Relative, "що щоб якщо коли як який яка яке які хто де куди чому бо поки хоча ніж"),
        (Negation, "не ні"),
        (Pronoun, "я ти він вона воно ми ви вони"),
        (Determiner, "цей ця це ці того тієї той ті мій моя моє мої твій наш наша наші ваш ваша його її їх їхній свій своя свої кожен кожна весь вся всі"),
        (Degree, "дуже більш менш майже лише тільки"),
        (Number, "два дві три чотири п'ять шість сім вісім дев'ять десять двадцять тридцять сорок сто тисяча тисячі тисяч мільйон мільйонів"),
        (Follower, "би б же"),
        (Auxiliary, "був була було були буде будуть є може можуть можна треба"),
    ]),
    with_ordinals(language("pl", &[
        (Preposition, "w we z ze na do od dla za po pod nad bez przy przez o u między przed podczas według oraz ku"),
        (Conjunction, "i a ale lub albo oraz czy"),
        (Relative, "że żeby aby jeśli gdy kiedy jak który która które którzy których co gdzie dlaczego ponieważ bo chociaż niż"),
        (Negation, "nie"),
        (Clitic, "się"),
        (Pronoun, "ja ty on ona ono my wy oni one"),
        (Determiner, "ten ta to te ci tego tej tych mój moja moje twój nasz nasza nasze wasz jego jej ich swój swoje każdy każda każde"),
        (Degree, "bardzo bardziej najbardziej prawie tylko"),
        (Number, "dwa dwie trzy cztery pięć sześć siedem osiem dziewięć dziesięć dwadzieścia trzydzieści sto tysiąc tysiące tysięcy milion milionów"),
        (Title, "pan pani dr prof św"),
        (Abbreviation, "nr str ul"),
        (Auxiliary, "jest są był była było byli będzie będą może mogą został została zostały"),
    ])),
    with_ordinals(language("cs", &[
        (Preposition, "v ve na s se z ze do od pro za po pod nad bez při přes o u mezi před k ke během podle kolem"),
        (Conjunction, "a i ale nebo ani"),
        (Relative, "že aby když jestli pokud jak který která které kteří co kde proč protože než kdo"),
        (Negation, "ne"),
        (Pronoun, "já ty on ona ono my vy oni"),
        (Determiner, "ten ta to ti ty tento tato toto můj moje tvůj náš naše váš jeho její jejich svůj každý každá"),
        (Degree, "velmi více nejvíce skoro jen pouze"),
        (Number, "dva dvě tři čtyři pět šest sedm osm devět deset dvacet třicet sto tisíc milion milionů"),
        (Title, "pan pana paní dr prof ing sv"),
        (Abbreviation, "č str"),
        (Auxiliary, "je jsou byl byla bylo byli bude budou může mohou jsem jsme"),
    ])),
    with_ordinals(language("sk", &[
        (Preposition, "v vo na s so z zo do od pre za po pod nad bez pri cez o u medzi pred k ku počas podľa okolo"),
        (Conjunction, "a i ale alebo ani"),
        (Relative, "že aby keď ak ako ktorý ktorá ktoré ktorí čo kde prečo pretože než kto"),
        (Negation, "nie"),
        (Clitic, "sa si"),
        (Pronoun, "ja ty on ona ono my vy oni"),
        (Determiner, "ten tá to tí tie tento táto toto môj moja moje tvoj náš naša naše váš jeho jej ich svoj každý každá"),
        (Degree, "veľmi viac najviac skoro len iba"),
        (Number, "dva dve tri štyri päť šesť sedem osem deväť desať dvadsať tridsať sto tisíc milión miliónov"),
        (Title, "pán pana pani dr prof ing sv"),
        (Abbreviation, "č str"),
        (Auxiliary, "je sú bol bola bolo boli bude budú môže môžu som sme"),
    ])),
    language("ro", &[
        (Determiner, "un o niște acest această acești aceste acel acea acei acele fiecare câțiva câteva"),
        (Preposition, "în la pe cu de din pentru prin spre fără sub peste între după până despre dintre lângă al a ai ale"),
        (Conjunction, "și sau dar iar ori"),
        (Relative, "că să dacă când care cum unde ce cine deoarece deși încât fiindcă"),
        (Negation, "nu"),
        (Clitic, "se mă te îl îi își îmi s-a"),
        (Pronoun, "eu tu el ea noi voi ei ele"),
        (Auxiliary, "este e sunt era erau am au ați fost va vor pot poate trebuie"),
        (Degree, "foarte mai prea atât aproape doar"),
        (Number, "doi două trei patru cinci șase șapte opt nouă zece douăzeci treizeci sută mie mii milion milioane"),
        (Title, "dl dna dr prof sfântul sfânta domnul doamna"),
        (Abbreviation, "nr pag"),
    ]),
    language("sv", &[
        (Determiner, "en ett den det de denna detta dessa min mitt mina din ditt dina hans hennes vår vårt våra deras sin sitt sina varje någon något några ingen"),
        (Preposition, "i på av för med till från om under över vid mot genom utan mellan efter före hos åt per"),
        (Conjunction, "och eller men samt"),
        (Relative, "att som när eftersom därför hur var varför medan innan än"),
        (Negation, "inte aldrig"),
        (Pronoun, "jag du han hon vi ni man"),
        (Auxiliary, "är har hade ska skulle kan kunde vill måste blir blev"),
        (Degree, "mycket så mer mest bara också alla"),
        (Number, "två tre fyra fem sex sju åtta nio tio tjugo trettio hundra tusen miljon miljoner"),
        (Abbreviation, "nr ca"),
    ]),
    with_ordinals(language("da", &[
        (Determiner, "en et den det de denne dette disse min mit mine din dit dine hans hendes vores deres sin sit sine hver nogle ingen"),
        (Preposition, "i på af for med til fra om under over ved mod gennem uden mellem efter før hos ad per"),
        (Conjunction, "og eller men samt"),
        (Relative, "at som når fordi da hvis hvor hvordan hvorfor hvad mens end"),
        (Negation, "ikke aldrig"),
        (Pronoun, "jeg du han hun vi man"),
        (Auxiliary, "er var har havde skal skulle kan kunne vil ville må bliver blev"),
        (Degree, "meget så mere mest kun også alle"),
        (Number, "to tre fire fem seks syv otte ni ti tyve tredive hundrede tusind million millioner"),
        (Abbreviation, "nr ca"),
    ])),
    with_ordinals(language("no", &[
        (Determiner, "en ei et den det de denne dette disse min mitt mine din ditt dine hans hennes vår vårt våre deres sin sitt sine hver noen ingen"),
        (Preposition, "i på av for med til fra om under over ved mot gjennom uten mellom etter før hos per"),
        (Conjunction, "og eller men samt"),
        (Relative, "at som når fordi da hvis hvor hvordan hvorfor hva mens enn"),
        (Negation, "ikke aldri"),
        (Pronoun, "jeg du han hun vi man"),
        (Auxiliary, "er var har hadde skal skulle kan kunne vil ville må blir ble"),
        (Degree, "veldig så mer mest bare også alle"),
        (Number, "to tre fire fem seks sju syv åtte ni ti tjue tretti hundre tusen million millioner"),
        (Abbreviation, "nr ca"),
    ])),
    language("ca", &[
        (Determiner, "el la els les l' un una uns unes aquest aquesta aquests aquestes aquell aquella cada algun alguna alguns algunes altre altra altres seu seva seus seves meu meva nostre nostra"),
        (Preposition, "a al als amb de del dels d' des en per pel pels sense sobre entre fins contra durant segons cap"),
        (Conjunction, "i o però ni sinó"),
        (Relative, "que qui quan on perquè si com mentre quin quina"),
        (Clitic, "em m' et t' es s' ens us li hi ho n'"),
        (Negation, "no"),
        (Auxiliary, "és són era eren ha han va van està estan pot poden té tenen hi"),
        (Degree, "molt molta més tan menys gairebé tot tota tots totes"),
        (Number, "dos dues tres quatre cinc sis set vuit nou deu vint trenta cent mil milió milions"),
        (Title, "sr sra dr dra sant santa"),
    ]),
    language("gl", &[
        (Determiner, "o a os as un unha uns unhas este esta estes estas ese esa aquel aquela meu miña seu súa seus súas noso nosa cada algún algunha outro outra"),
        (Preposition, "ao á aos ás con de do da dos das en no na nos nas por polo pola para sen sobre entre ata desde contra durante"),
        (Conjunction, "e ou pero nin senón"),
        (Relative, "que quen cando como onde porque se mentres"),
        (Clitic, "me te lle lles"),
        (Negation, "non"),
        (Auxiliary, "é son era eran foi está están ten teñen vai van pode poden hai"),
        (Degree, "moi máis tan menos case todo toda todos todas"),
        (Number, "dous dúas tres catro cinco seis sete oito nove dez vinte trinta cen mil millón millóns"),
        (Title, "sr sra dr dra san santa"),
    ]),
    language("el", &[
        (Determiner, "ο η το οι τα τον την τους τις του της των ένας μια μία ένα έναν αυτός αυτή αυτό αυτοί αυτές κάθε"),
        (Preposition, "σε στο στη στην στον στους στις στα από για με χωρίς μέχρι προς κατά μετά πριν ανάμεσα εναντίον"),
        (Conjunction, "και κι ή αλλά ούτε"),
        (Relative, "ότι που αν όταν γιατί πως πώς όπως επειδή ενώ αφού τι ποιος"),
        (Clitic, "να θα μου σου μας σας"),
        (Negation, "δεν δε μην μη"),
        (Auxiliary, "είναι ήταν έχει έχουν είχε"),
        (Degree, "πολύ πιο τόσο σχεδόν μόνο όλα όλοι όλες"),
        (Number, "δύο τρεις τρία τέσσερις τέσσερα πέντε έξι επτά οκτώ εννέα δέκα είκοσι τριάντα εκατό χίλια χιλιάδες εκατομμύρια"),
    ]),
    with_ordinals(language("hu", &[
        (Determiner, "a az egy ez ezek azok minden néhány"),
        (Conjunction, "és vagy de meg hanem illetve"),
        (Relative, "hogy ha mert amikor ami aki amely mint míg ahol miért"),
        (Negation, "nem ne sem"),
        (Degree, "nagyon igen csak majdnem több"),
        (Number, "két kettő három négy öt hat hét nyolc kilenc tíz húsz harminc száz ezer millió"),
        (Follower, "után előtt alatt között miatt szerint nélkül felé mellett fölött felett számára által iránt ellen óta is"),
    ])),
    language("tr", &[
        (Determiner, "bir bu şu her bazı tüm bütün hiçbir"),
        (Conjunction, "ve veya ya ama fakat"),
        (Relative, "çünkü eğer ne nasıl neden"),
        (Degree, "çok daha en pek"),
        (Number, "iki üç dört beş altı yedi sekiz dokuz on yirmi otuz kırk elli yüz bin milyon milyar"),
        (Follower, "için gibi kadar ile sonra önce göre karşı rağmen dolayı üzere mi mı mu mü de da ki değil"),
    ]),
    with_ordinals(language("fi", &[
        (Determiner, "tämä tuo se nämä nuo ne tämän sen joka"),
        (Conjunction, "ja tai mutta sekä eli"),
        (Relative, "että jos kun koska jotka jonka mikä vaikka kuin miksi"),
        (Negation, "ei en et emme ette eivät"),
        (Pronoun, "minä sinä hän me te he"),
        (Auxiliary, "on ovat oli olivat olen ole"),
        (Degree, "hyvin erittäin niin vain melkein"),
        (Number, "kaksi kolme neljä viisi kuusi seitsemän kahdeksan yhdeksän kymmenen sata tuhat miljoona miljoonaa"),
        (Follower, "kanssa jälkeen aikana mukaan takia vuoksi välillä kautta päällä alla luona"),
    ])),
    with_ordinals(language("et", &[
        (Determiner, "see need selle iga"),
        (Conjunction, "ja või aga ning"),
        (Relative, "et kui sest kes mis kuigi nagu miks"),
        (Negation, "ei ära"),
        (Pronoun, "ma sa ta me te nad"),
        (Auxiliary, "on oli olid"),
        (Degree, "väga kõige ainult peaaegu"),
        (Number, "kaks kolm neli viis kuus seitse kaheksa üheksa kümme sada tuhat miljon miljonit"),
        (Follower, "järgi jaoks pärast ajal kaudu vahel juures"),
    ])),
    language("bg", &[
        (Preposition, "в във на с със от до за по под над без при през между пред към около след срещу"),
        (Conjunction, "и а но или"),
        (Relative, "че ако когато как който която което които защото защо кой къде докато"),
        (Clitic, "да ще се си ме те го ги му"),
        (Negation, "не ни"),
        (Pronoun, "аз ти той тя то ние вие"),
        (Determiner, "този тази това тези един една едно всеки всяка"),
        (Auxiliary, "е са беше бяха съм има"),
        (Degree, "много най почти само"),
        (Number, "два две три четири пет шест седем осем девет десет двадесет сто хиляда хиляди милион милиона"),
    ]),
    with_ordinals(language("hr", &[
        (Preposition, "u na s sa od do za po pod nad bez pri kroz o između pred k ka iz prema protiv oko nakon"),
        (Conjunction, "i a ali ili ni"),
        (Relative, "da ako kad kada kako koji koja koje što jer dok gdje gde zašto nego"),
        (Clitic, "se mi ti ga mu ih"),
        (Negation, "ne nije"),
        (Pronoun, "ja on ona ono vi oni"),
        (Auxiliary, "je su sam si smo ste bio bila bilo ću ćeš će ćemo ćete"),
        (Determiner, "ovaj ova ovo taj ta to svaki svaka"),
        (Degree, "vrlo jako više skoro samo"),
        (Number, "dva dvije dve tri četiri pet šest sedam osam devet deset dvadeset sto tisuća hiljada milijun miliona"),
        (Abbreviation, "br str"),
    ])),
    with_ordinals(language("sl", &[
        (Preposition, "v na s z od do za po pod nad brez pri skozi o med pred k h iz proti okoli"),
        (Conjunction, "in a ali pa ter"),
        (Relative, "da če ko kako ki ker kateri katera dokler kje zakaj kot"),
        (Clitic, "se mi ga mu jih"),
        (Negation, "ne ni"),
        (Pronoun, "jaz ti on ona vi oni"),
        (Auxiliary, "je so sem si smo ste bo bom bodo bil bila"),
        (Determiner, "ta to vsak vsaka"),
        (Degree, "zelo bolj skoraj samo"),
        (Number, "dva dve tri štiri pet šest sedem osem devet deset dvajset sto tisoč milijon milijonov"),
        (Abbreviation, "št str"),
    ])),
    language("lt", &[
        (Preposition, "į iš su be apie prie per po prieš nuo iki už dėl tarp ant pagal"),
        (Conjunction, "ir o bet ar arba"),
        (Relative, "kad jei kai kaip kuris kuri kurie nes kas kur kodėl nors"),
        (Negation, "ne"),
        (Pronoun, "aš tu jis ji mes jūs jie"),
        (Auxiliary, "yra buvo"),
        (Determiner, "šis ši šie tas ta tie kiekvienas"),
        (Degree, "labai daugiau beveik tik"),
        (Number, "du dvi trys keturi penki šeši septyni aštuoni devyni dešimt šimtas tūkstantis tūkstančių milijonas milijonų"),
    ]),
    with_ordinals(language("lv", &[
        (Preposition, "no uz ar bez par pie pēc pirms līdz starp zem virs caur"),
        (Conjunction, "un bet vai"),
        (Relative, "ka ja kad kā kurš kura kas jo kur kāpēc"),
        (Negation, "ne"),
        (Pronoun, "es tu viņš viņa mēs jūs viņi"),
        (Auxiliary, "ir bija"),
        (Determiner, "šis šī tas tā katrs"),
        (Degree, "ļoti vairāk gandrīz tikai"),
        (Number, "divi divas trīs četri pieci seši septiņi astoņi deviņi desmit simts tūkstotis tūkstoši miljons miljoni"),
    ])),
    language("mt", &[
        (Preposition, "ta' ta fi fil ma' minn għal għall bi bil sa bejn"),
        (Conjunction, "u jew imma"),
        (Relative, "li jekk meta għax kif fejn"),
        (Negation, "ma mhux"),
        (Determiner, "il l kull dan din dawn"),
    ]),
    language("ar", &[
        (Preposition, "في من إلى الى على عن مع بين بعد قبل حتى منذ عند خلال حول دون تحت فوق ضد نحو لدى عبر بدون أمام وراء داخل خارج"),
        (Conjunction, "و أو او ثم لكن بل إلا الا"),
        (Relative, "أن ان إن التي الذي الذين ما إذا اذا لأن لان كما حيث عندما بينما لو كي"),
        (Negation, "لا لم لن ليس ليست غير"),
        (Determiner, "هذا هذه ذلك تلك هؤلاء كل بعض جميع أي"),
        (Auxiliary, "قد لقد سوف كان كانت يكون تكون"),
        (Pronoun, "هو هي هم أنا انا نحن أنت انت"),
        (Number, "ثلاثة أربعة خمسة ستة سبعة ثمانية تسعة عشرة عشرون ثلاثون مئة مائة ألف مليون مليار ثلاث أربع خمس ست سبع ثمان تسع عشر"),
    ]),
    language("he", &[
        (Preposition, "של את עם על אל מן בין לפני אחרי עד אצל ללא בלי נגד מול תחת לפי כמו"),
        (Conjunction, "או אבל אך אלא"),
        (Relative, "כי אם אשר מה מי איך איפה למה כאשר"),
        (Negation, "לא אין"),
        (Determiner, "כל איזה"),
        (Pronoun, "הוא היא הם הן אני אנחנו אתה אתם"),
        (Degree, "יותר"),
        (Follower, "מאוד הזה הזאת האלה"),
    ]),
    language("fa", &[
        (Preposition, "در به از با برای تا بر بی بدون بین درباره طبق"),
        (Conjunction, "و یا اما ولی"),
        (Relative, "که اگر چون وقتی زیرا"),
        (Determiner, "این آن هر یک چند همه"),
        (Clitic, "می نمی"),
        (Degree, "خیلی بسیار"),
        (Follower, "را ها های"),
    ]),
    language("hi", &[
        (Follower, "का की के को से में पर ने तक वाला वाली वाले है हैं था थी थे गा गी गे भी ही तो"),
        (Conjunction, "और या लेकिन मगर परंतु"),
        (Relative, "कि अगर जब जो क्योंकि यदि"),
        (Negation, "नहीं न मत"),
        (Determiner, "यह वह इस उस इन उन ये वे एक हर कुछ मेरा मेरी मेरे हमारा हमारी हमारे आपका आपकी आपके अपना अपनी अपने"),
        (Degree, "बहुत सबसे ज़्यादा ज्यादा"),
        (Number, "दो तीन चार पांच पाँच छह सात आठ नौ दस सौ हज़ार हजार लाख करोड़"),
    ]),
    language("ur", &[
        (Follower, "کا کی کے کو سے میں پر نے تک والا والی والے ہے ہیں تھا تھی تھے گا گی گے بھی ہی تو"),
        (Conjunction, "اور یا لیکن مگر"),
        (Relative, "کہ اگر جب جو کیونکہ"),
        (Negation, "نہیں نہ مت"),
        (Determiner, "یہ وہ اس ان ایک ہر کچھ میرا میری ہمارا ہماری"),
        (Degree, "بہت زیادہ"),
    ]),
    language("ko", &[
        (Determiner, "이 그 저 한 모든 어떤 이런 그런 저런 새 새로운 많은 각 여러 다른 무슨 어느 약"),
        (Number, "두 세 네 다섯 여섯 일곱 여덟 아홉 열 스무 몇 수십 수백"),
        (Degree, "더 가장 매우 아주 너무 제일 정말"),
        (Negation, "안 못"),
        (Conjunction, "및 또는 그리고 하지만 그러나 그래서 그런데"),
        (Follower, "수 것 것을 것이 것은 것도 것으로 것입니다 거 게 때 때는 때문에 때문 뿐 만큼 대로 줄 적 등 중 중에 후 후에 전 전에 동안 있다 있는 있습니다 있어요 없다 없는 없습니다 없어요 합니다 했습니다 대해 대한 위해 위한 통해 통한 관해 관한 의해"),
    ]),
    language("id", &[
        (Preposition, "di ke dari pada untuk dengan oleh tentang dalam antara tanpa kepada sampai bagi"),
        (Conjunction, "dan atau tetapi tapi namun"),
        (Relative, "yang bahwa jika kalau ketika karena saat agar"),
        (Negation, "tidak bukan belum tak"),
        (Auxiliary, "akan sudah telah sedang bisa dapat harus adalah"),
        (Degree, "sangat lebih paling hampir hanya"),
        (Determiner, "sebuah seorang para setiap semua"),
        (Pronoun, "saya aku dia mereka kami kita"),
        (Number, "dua tiga empat lima enam tujuh delapan sembilan sepuluh ratus ribu juta miliar"),
        (Follower, "ini itu"),
    ]),
    language("vi", &[
        (Preposition, "của trong trên với cho từ đến ở về bằng theo tại"),
        (Conjunction, "và hoặc nhưng"),
        (Relative, "mà rằng nếu khi vì là"),
        (Negation, "không chưa chẳng"),
        (Determiner, "một các những mỗi mọi"),
        (Auxiliary, "đã đang sẽ được bị"),
        (Degree, "rất"),
        (Number, "hai ba bốn năm sáu bảy tám chín mười trăm nghìn triệu tỷ"),
        (Follower, "này đó kia ấy"),
    ]),
];

/// Words of the languages written without spaces, looked up on whole words
/// found by a phrase model rather than on what the engine wrote.
static CHINESE: Language = language("zh", &[
    (Preposition, "在 从 從 把 被 对 對 跟 向 往 给 給 为 為 比 由 以 对于 對於 关于 關於 通过 通過 根据 根據 为了 為了"),
    (Conjunction, "和 与 與 及 以及 或 或者 但 但是 而 而且 并且 並且 所以 可是 不过 不過"),
    (Relative, "如果 因为 因為 虽然 雖然 当 當 既然 只要"),
    (Negation, "不 没 沒 没有 沒有 不会 不會 不能"),
    (Degree, "很 太 更 最 非常 就 都 也 还 還 再 又 才 只 已经 已經"),
    (Auxiliary, "是 会 會 能 可以 要 应该 應該"),
    (Determiner, "这 這 那 每 各 某 这个 這個 那个 那個 一个 一個 这些 這些 那些 我的 你的 他的 她的 我们的 我們的"),
    (Follower, "的 地 得 了 着 著 过 過 吗 嗎 呢 吧 啊 呀 嘛 们 們 里 裡 上 中 下 时 時 后 後"),
]);

static THAI: Language = language("th", &[
    (Preposition, "ของ ใน จาก กับ โดย เพื่อ บน สำหรับ ตาม ถึง ระหว่าง แก่ ต่อ"),
    (Conjunction, "และ หรือ แต่"),
    (Relative, "ที่ ซึ่ง ว่า ถ้า เมื่อ เพราะ อัน"),
    (Negation, "ไม่"),
    (Auxiliary, "จะ กำลัง เป็น คือ ต้อง ควร อาจ เคย"),
    (Determiner, "การ ความ ทุก บาง หลาย"),
    (Follower, "นี้ นั้น โน้น แล้ว อยู่ มาก ด้วย กัน ครับ ค่ะ คะ นะ เลย"),
]);

type Lexicon = HashMap<&'static str, Vec<(&'static str, Roles)>>;

fn lexicon(languages: impl IntoIterator<Item = &'static Language>) -> Lexicon {
    let mut lexicon = Lexicon::new();
    for language in languages {
        for (role, words) in language.words {
            for word in words.split(' ') {
                let entries = lexicon.entry(word).or_default();
                match entries.iter_mut().find(|(code, _)| *code == language.code) {
                    Some((_, roles)) => *roles = roles.with(*role),
                    None => entries.push((language.code, Roles::default().with(*role))),
                }
            }
        }
    }
    lexicon
}

static LEXICON: Lazy<Lexicon> = Lazy::new(|| lexicon(LANGUAGES.iter().chain([&CHINESE, &THAI])));

impl Language {
    pub const fn chinese() -> &'static Self {
        &CHINESE
    }

    pub const fn thai() -> &'static Self {
        &THAI
    }

    /// The language a tag like "pt-BR" names, when there is a list for it.
    pub fn named(tag: &str) -> Option<&'static Self> {
        let primary = tag.split(['-', '_']).next().unwrap_or(tag).to_ascii_lowercase();
        let code = match primary.as_str() {
            "nb" | "nn" => "no",
            "iw" => "he",
            "in" | "ms" => "id",
            "sr" | "bs" | "sh" => "hr",
            other => other,
        };
        LANGUAGES.iter().find(|language| language.code == code)
    }

    /// The language a text is in, judged by its function words. `stated` is
    /// what the engine or the user says, which stands unless the text clearly
    /// says otherwise (a translation, for example).
    pub fn of_text(text: &str, stated: &str) -> Option<&'static Self> {
        let mut words = 0usize;
        let mut hits: HashMap<&'static str, usize> = HashMap::new();
        for word in text.split_whitespace() {
            let word = lookup_key(word);
            if word.is_empty() {
                continue;
            }
            words += 1;
            for (code, _) in LEXICON.get(word.as_str()).into_iter().flatten() {
                *hits.entry(code).or_default() += 1;
            }
        }
        let count = |language: &Language| hits.get(language.code).copied().unwrap_or(0);
        // Ties go to the first in the list, so compare from the end.
        let likeliest = LANGUAGES.iter().rev().max_by_key(|language| count(language));

        let known = !matches!(stated.to_ascii_lowercase().as_str(), "" | "auto" | "none" | "und" | "mul");
        if known {
            let named = Self::named(stated)?;
            let clear = likeliest.is_some_and(|other| count(other) > count(named) * 3 / 2 + 2);
            return if clear { likeliest } else { Some(named) };
        }
        likeliest.filter(|language| count(language) >= 3 && count(language) * 10 >= words)
    }

    /// The roles of a word given in lowercase.
    pub fn roles(&self, word: &str) -> Roles {
        LEXICON
            .get(word)
            .and_then(|entries| entries.iter().find(|(code, _)| *code == self.code))
            .map_or(Roles::default(), |(_, roles)| *roles)
    }
}

/// A word as the lists spell it: lowercase, with straight apostrophes and
/// without the punctuation around it.
pub(super) fn lookup_key(word: &str) -> String {
    let word = word.replace('\u{2019}', "'").to_lowercase();
    let start = word.find(char::is_alphanumeric).unwrap_or(word.len());
    // An elided word keeps its apostrophe: "l'" and "ta'" are in the lists.
    word[start..].trim_end_matches(|c: char| !c.is_alphanumeric() && c != '\'' && !is_mark(c)).to_string()
}

/// Combining vowel signs, as in Hindi, are part of a word's spelling.
fn is_mark(c: char) -> bool {
    matches!(c as u32,
        0x0300..=0x036F | 0x0591..=0x05C7 | 0x064B..=0x0652 | 0x0900..=0x0903 | 0x093A..=0x094F | 0x0951..=0x0957
        | 0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_list_is_reachable() {
        for language in LANGUAGES.iter().chain([&CHINESE, &THAI]) {
            for (role, words) in language.words {
                for word in words.split(' ') {
                    assert!(!word.is_empty(), "{} has a double space", language.code);
                    assert_eq!(lookup_key(word).trim_start_matches('\''), word.trim_start_matches('\''), "{}", language.code);
                    assert!(language.roles(word).has(*role), "{} {word}", language.code);
                }
            }
        }
    }

    #[test]
    fn languages_are_found_by_tag_or_by_their_words() {
        assert_eq!(Language::named("pt-BR").unwrap().code, "pt");
        assert_eq!(Language::named("nb").unwrap().code, "no");
        assert!(Language::named("sw").is_none());

        let spanish = "Se recomienda a los viajeros que se informen sobre el clima de la zona que visitan";
        let english = "However, due to the slow communication channels, styles in the west could lag behind";
        assert_eq!(Language::of_text(spanish, "auto").unwrap().code, "es");
        assert_eq!(Language::of_text(english, "").unwrap().code, "en");
        // A translation keeps the label of what was spoken, but the text is what counts.
        assert_eq!(Language::of_text(english, "es").unwrap().code, "en");
        // A short text says too little to overrule the label, or to guess from.
        assert_eq!(Language::of_text("No.", "es").unwrap().code, "es");
        assert!(Language::of_text("No.", "auto").is_none());
        // A language without a list gets none, not a lookalike's.
        assert!(Language::of_text("habari ya asubuhi", "sw").is_none());
    }
}
