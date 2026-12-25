var installer = new ActiveXObject('WindowsInstaller.Installer');
var database = installer.OpenDatabase(WScript.Arguments.Item(0), 0);
WScript.Echo(database.SummaryInformation(0).Property(7));

var properties = ['ProductVersion', 'ProductLanguage'];
for (var i = 0; i < properties.length; i++) {
  var view = database.OpenView("SELECT `Value` FROM `Property` WHERE `Property` = '" + properties[i] + "'");
  view.Execute();
  WScript.Echo(view.Fetch().StringData(1));
  view.Close();
}
